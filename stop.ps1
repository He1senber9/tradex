<#
.SYNOPSIS
    停止 trade-web 本地开发服务（Windows PowerShell）。

.PARAMETER All
    同时执行 docker compose stop postgres 停止 PostgreSQL 容器。

.EXAMPLE
    .\stop.ps1
    .\stop.ps1 -All
#>

param(
    [switch]$All
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = $PSScriptRoot
Set-Location -LiteralPath $RepoRoot

$LogDir = 'logs'
$PidFile = Join-Path $LogDir 'trade-web.pid'

# 1. 停止 trade-web 进程。
if (-not (Test-Path -LiteralPath $PidFile)) {
    Write-Host "未找到 PID 文件（$PidFile），trade-web 可能未在运行。"
} else {
    $pidText = (Get-Content -LiteralPath $PidFile -Raw).Trim()
    $processId = 0
    if (-not [int]::TryParse($pidText, [ref]$processId)) {
        Write-Host "PID 文件内容无效（$pidText），清理 PID 文件。" -ForegroundColor Yellow
    } else {
        $process = Get-Process -Id $processId -ErrorAction SilentlyContinue
        if (-not $process) {
            Write-Host "PID $processId 已不存在，清理 PID 文件。"
        } elseif ($process.ProcessName -ne 'trade-web') {
            Write-Host "PID $processId 当前进程为 $($process.ProcessName)，不是 trade-web，跳过停止并清理 PID 文件。" -ForegroundColor Yellow
        } else {
            Write-Host "==> 停止 trade-web (PID $processId)..."
            Stop-Process -Id $processId -Force -ErrorAction SilentlyContinue
            $stopped = $false
            for ($attempt = 1; $attempt -le 15; $attempt++) {
                if (-not (Get-Process -Id $processId -ErrorAction SilentlyContinue)) {
                    $stopped = $true
                    break
                }
                Start-Sleep -Seconds 1
            }
            if (-not $stopped) {
                Write-Host "进程 $processId 未在 15 秒内退出，请手动检查。" -ForegroundColor Red
            } else {
                Write-Host 'trade-web 已停止。'
            }
        }
    }
    Remove-Item -LiteralPath $PidFile -Force -ErrorAction SilentlyContinue
}

# 2. 可选：停止 PostgreSQL 容器（默认保留，方便下次快速启动）。
if ($All) {
    if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
        Write-Host '未找到 docker，无法停止 PostgreSQL 容器。' -ForegroundColor Red
        exit 1
    }
    Write-Host '==> 停止 PostgreSQL 容器...'
    & docker compose stop postgres
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'docker compose stop postgres 失败。' -ForegroundColor Red
        exit 1
    }
    Write-Host 'PostgreSQL 已停止。'
}
