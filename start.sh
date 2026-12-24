#!/usr/bin/env bash
# 启动 trade-web 本地开发服务。
#
# 依赖：Docker（PostgreSQL 容器）与 Rust 工具链。
# 用法：./start.sh
set -euo pipefail

# 所有路径相对脚本所在目录（仓库根目录），避免从其他目录调用时失效。
cd "$(dirname "$0")"

PID_FILE="logs/trade-web.pid"

# 判断本机是否具备启动所需命令。
require_command() {
  local name="$1"
  local hint="$2"
  if ! command -v "$name" >/dev/null 2>&1; then
    echo "未找到 $name：$hint" >&2
    exit 1
  fi
}

# 探测 TCP 端口是否可连接；优先使用 Bash 内置 /dev/tcp，macOS 可回退 nc。
port_open() {
  local host="$1"
  local port="$2"
  if (exec 3<>"/dev/tcp/$host/$port") 2>/dev/null; then
    exec 3>&- 3<&-
    return 0
  fi
  if command -v nc >/dev/null 2>&1 && nc -z "$host" "$port" >/dev/null 2>&1; then
    return 0
  fi
  return 1
}

# 加载 docker compose 变量及可选的环境变量覆盖（主要配置来自 config.yml）。
if [[ -f .env ]]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
fi

if [[ -z "${CONFIG_FILE:-}" && ! -f config.yml ]]; then
  echo "警告：未找到 config.yml，请先执行 cp config.example.yml config.yml 并填写配置。" >&2
fi

POSTGRES_DB="${POSTGRES_DB:-tradex}"
POSTGRES_USER="${POSTGRES_USER:-tradex}"

# 应用日志目录（应用会在文件名中插入日期，如 trade-web_2026-12-18.log）。
LOG_DIR="${LOG_DIR:-logs}"
# 进程 stdout/stderr 单独存放，避免与应用的日志混淆。
CONSOLE_LOG_FILE="$LOG_DIR/trade-web.console.log"

# 1. 若服务已在运行则直接退出，避免重复启动。
if [[ -f "$PID_FILE" ]] && kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
  echo "trade-web 已在运行 (PID $(cat "$PID_FILE"))"
  exit 0
fi
rm -f "$PID_FILE"

# 2. 确保 PostgreSQL 容器运行（幂等）。
require_command docker "请安装 Docker Desktop 或 Docker Engine，并确保 docker 在 PATH 中。"
require_command cargo "请安装 Rust 工具链，并确保 cargo 在 PATH 中。"
echo "==> 确保 PostgreSQL 容器运行..."
docker compose up -d postgres

# 3. 等待数据库就绪（最多 60 秒）。
echo "==> 等待 PostgreSQL 就绪..."
ready=false
attempt=1
while (( attempt <= 60 )); do
  if docker compose exec -T postgres pg_isready -U "$POSTGRES_USER" -d "$POSTGRES_DB" >/dev/null 2>&1; then
    ready=true
    break
  fi
  attempt=$((attempt + 1))
  sleep 1
done
if [[ "$ready" != true ]]; then
  echo "PostgreSQL 未在 60 秒内就绪，请检查容器状态：docker compose ps" >&2
  exit 1
fi
echo "==> PostgreSQL 已就绪"

# 4. 编译（增量编译，已编译时很快）。
echo "==> 编译 trade-web..."
cargo build -p trade-web

# 5. 后台启动服务。应用自身写入按日/按大小滚动的 APP_LOG_FILE，
#    这里仅收集进程控制台输出（包括启动早期错误）到 CONSOLE_LOG_FILE。
mkdir -p "$LOG_DIR"
printf '\n===== trade-web 启动 %s =====\n' "$(date '+%Y-%m-%d %H:%M:%S')" >>"$CONSOLE_LOG_FILE"
echo "==> 启动 trade-web（日志目录：$LOG_DIR）"
nohup ./target/debug/trade-web >>"$CONSOLE_LOG_FILE" 2>&1 &
echo $! >"$PID_FILE"

# 6. 等待服务真正监听端口（失败则提前报错并打印日志）。
BIND_ADDRESS="${BIND_ADDRESS:-0.0.0.0:3000}"
HOST="${BIND_ADDRESS%:*}"
PORT="${BIND_ADDRESS##*:}"
# 0.0.0.0 无法直接连接，改用回环地址做存活探测。
[[ "$HOST" == "0.0.0.0" || "$HOST" == "::" ]] && HOST="127.0.0.1"

echo "==> 等待服务监听 $HOST:$PORT ..."
attempt=1
while (( attempt <= 30 )); do
  if ! kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
    echo "trade-web 启动失败，日志如下：" >&2
    tail -n 50 "$CONSOLE_LOG_FILE" >&2
    rm -f "$PID_FILE"
    exit 1
  fi
  if port_open "$HOST" "$PORT"; then
    echo "==> trade-web 已启动 (PID $(cat "$PID_FILE"))"
    echo "    访问地址: http://$HOST:$PORT"
    echo "    日志目录: $LOG_DIR（当日文件如 trade-web_$(date +%Y-%m-%d).log）"
    exit 0
  fi
  attempt=$((attempt + 1))
  sleep 1
done

echo "trade-web 未在 30 秒内监听端口，请查看日志：$LOG_DIR / $CONSOLE_LOG_FILE" >&2
exit 1
