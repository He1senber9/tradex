<#
.SYNOPSIS
    启动 trade-web 本地开发服务（Windows PowerShell）。

.DESCRIPTION
    行为与 start.sh 对齐：
    1. 加载 .env（若存在）；
    2. 检查 config.yml 是否缺失；
    3. 使用 docker compose 启动并等待 PostgreSQL 就绪；
    4. cargo build -p trade-web；
    5. 后台启动 target\debug\trade-web.exe；
    6. 写入 PID 文件并等待端口监听。

.NOTES
    需要已安装并运行的 Docker Desktop、Rust 工具链和 PowerShell。
#>

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = $PSScriptRoot
Set-Location -LiteralPath $RepoRoot

function Fail {
    param([Parameter(Mandatory = $true)][string]$Message)
    Write-Host $Message -ForegroundColor Red
    exit 1
}

function Import-DotEnvFile {
    param([Parameter(Mandatory = $true)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return
    }
    foreach ($line in Get-Content -LiteralPath $Path) {
        $trimmed = $line.Trim()
        if ($trimmed.Length -eq 0 -or $trimmed.StartsWith('#')) {
            continue
        }
        if ($trimmed.StartsWith('export ')) {
            $trimmed = $trimmed.Substring(7).TrimStart()
        }
        $equalsIndex = $trimmed.IndexOf('=')
        if ($equalsIndex -le 0) {
            continue
        }
        $key = $trimmed.Substring(0, $equalsIndex).Trim()
        $value = $trimmed.Substring($equalsIndex + 1).Trim()
        if ($value.Length -ge 2) {
            $quotedByDouble = $value.StartsWith('"') -and $value.EndsWith('"')
            $quotedBySingle = $value.StartsWith("'") -and $value.EndsWith("'")
            if ($quotedByDouble -or $quotedBySingle) {
                $value = $value.Substring(1, $value.Length - 2)
            }
        }
        Set-Item -Path "Env:$key" -Value $value
    }
}

function Test-TcpPort {
    param(
        [Parameter(Mandatory = $true)][string]$TargetHost,
        [Parameter(Mandatory = $true)][int]$Port
    )
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $async = $client.BeginConnect($TargetHost, $Port, $null, $null)
        if ($async.AsyncWaitHandle.WaitOne(500)) {
            $client.EndConnect($async)
            return $client.Connected
        }
        return $false
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

function Show-ConsoleLogTail {
    param([Parameter(Mandatory = $true)][string]$Path)
    if (Test-Path -LiteralPath $Path) {
        Get-Content -LiteralPath $Path -Tail 50 -ErrorAction SilentlyContinue | ForEach-Object {
            Write-Host $_
        }
    }
}

Import-DotEnvFile -Path (Join-Path $RepoRoot '.env')

if (-not $env:CONFIG_FILE -and -not (Test-Path -LiteralPath (Join-Path $RepoRoot 'config.yml'))) {
    Write-Host '警告：未找到 config.yml，请先执行 Copy-Item config.example.yml config.yml 并填写配置。' -ForegroundColor Yellow
}

if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    Fail '未找到 docker，请安装并启动 Docker Desktop，并确保 docker 在 PATH 中。'
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Fail '未找到 cargo，请安装 Rust 工具链并确保 cargo 在 PATH 中。'
}

$LogDir = if ($env:LOG_DIR) { $env:LOG_DIR } else { 'logs' }
$PidFile = Join-Path $LogDir 'trade-web.pid'
$ConsoleLogFile = Join-Path $LogDir 'trade-web.console.log'
$ConsoleErrorLogFile = Join-Path $LogDir 'trade-web.console.err.log'
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

# 1. 若服务已在运行则直接退出，避免重复启动。
if (Test-Path -LiteralPath $PidFile) {
    $pidText = (Get-Content -LiteralPath $PidFile -Raw).Trim()
    $existingPid = 0
    if ([int]::TryParse($pidText, [ref]$existingPid)) {
        $existingProcess = Get-Process -Id $existingPid -ErrorAction SilentlyContinue
        if ($existingProcess -and $existingProcess.ProcessName -eq 'trade-web') {
            Write-Host "trade-web 已在运行 (PID $existingPid)"
            exit 0
        }
    }
    Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
}

# 2. 确保 PostgreSQL 容器运行（幂等）。
Write-Host '==> 确保 PostgreSQL 容器运行...'
& docker compose up -d postgres
if ($LASTEXITCODE -ne 0) {
    Fail 'docker compose up -d postgres 失败。'
}

$PostgresDb = if ($env:POSTGRES_DB) { $env:POSTGRES_DB } else { 'tradex' }
$PostgresUser = if ($env:POSTGRES_USER) { $env:POSTGRES_USER } else { 'tradex' }

# 3. 等待数据库就绪（最多 60 秒）。
Write-Host '==> 等待 PostgreSQL 就绪...'
$ready = $false
for ($attempt = 1; $attempt -le 60; $attempt++) {
    & docker compose exec -T postgres pg_isready -U $PostgresUser -d $PostgresDb *> $null
    if ($LASTEXITCODE -eq 0) {
        $ready = $true
        break
    }
    Start-Sleep -Seconds 1
}
if (-not $ready) {
    Fail 'PostgreSQL 未在 60 秒内就绪，请检查容器状态：docker compose ps'
}
Write-Host '==> PostgreSQL 已就绪'

# 4. 编译 trade-web。
Write-Host '==> 编译 trade-web...'
if (-not $env:CARGO_PROFILE_DEV_DEBUG) {
    # 规避 Windows 下 ring 调试信息编译问题；如需要完整调试信息可预先设置该变量。
    $env:CARGO_PROFILE_DEV_DEBUG = '0'
}
& cargo build -p trade-web
if ($LASTEXITCODE -ne 0) {
    Fail 'cargo build -p trade-web 失败。'
}
$ExePath = Join-Path $RepoRoot 'target\debug\trade-web.exe'
if (-not (Test-Path -LiteralPath $ExePath)) {
    Fail "未找到编译产物：$ExePath"
}

# 5. 后台启动服务。
Write-Host "==> 启动 trade-web（日志目录：$LogDir）..."
$startedAt = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
Add-Content -LiteralPath $ConsoleLogFile -Value "`n===== trade-web 启动 $startedAt ====="
$process = Start-Process -FilePath $ExePath `
    -WorkingDirectory $RepoRoot `
    -RedirectStandardOutput $ConsoleLogFile `
    -RedirectStandardError $ConsoleErrorLogFile `
    -WindowStyle Hidden `
    -PassThru
Set-Content -LiteralPath $PidFile -Value $process.Id -Encoding Ascii

# 6. 等待服务真正监听端口（失败则提前报错并打印日志）。
$bindAddress = if ($env:BIND_ADDRESS) { $env:BIND_ADDRESS } else { '0.0.0.0:3000' }
$lastColon = $bindAddress.LastIndexOf(':')
if ($lastColon -lt 0) {
    Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
    Fail "BIND_ADDRESS 格式无效：$bindAddress（应类似 127.0.0.1:3000）"
}
$bindHost = $bindAddress.Substring(0, $lastColon).Trim('[', ']')
$bindPortText = $bindAddress.Substring($lastColon + 1)
$bindPort = 0
if (-not [int]::TryParse($bindPortText, [ref]$bindPort) -or $bindPort -le 0 -or $bindPort -gt 65535) {
    Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
    Fail "BIND_ADDRESS 端口无效：$bindAddress"
}
$probeHost = $bindHost
if ($probeHost -eq '0.0.0.0' -or $probeHost -eq '::' -or $probeHost -eq '') {
    $probeHost = '127.0.0.1'
}

Write-Host "==> 等待服务监听 ${probeHost}:${bindPort} ..."
for ($attempt = 1; $attempt -le 30; $attempt++) {
    $running = Get-Process -Id $process.Id -ErrorAction SilentlyContinue
    if (-not $running) {
        Write-Host 'trade-web 启动失败，控制台日志如下：' -ForegroundColor Red
        Show-ConsoleLogTail -Path $ConsoleLogFile
        Show-ConsoleLogTail -Path $ConsoleErrorLogFile
        Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
        exit 1
    }
    if (Test-TcpPort -TargetHost $probeHost -Port $bindPort) {
        Write-Host "==> trade-web 已启动 (PID $($process.Id))"
        Write-Host "    访问地址: http://${probeHost}:${bindPort}"
        Write-Host "    日志目录: $LogDir（应用日志按日期滚动，如 trade-web_$((Get-Date).ToString('yyyy-MM-dd')).log）"
        exit 0
    }
    Start-Sleep -Seconds 1
}

Write-Host "trade-web 未在 30 秒内监听端口，请查看日志：$ConsoleLogFile / $ConsoleErrorLogFile" -ForegroundColor Red
Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
exit 1
