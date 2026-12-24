#!/usr/bin/env bash
# 停止 trade-web 本地开发服务。
#
# 用法：
#   ./stop.sh            只停止 trade-web 进程
#   ./stop.sh --all      同时停止 PostgreSQL 容器
set -euo pipefail

# 所有路径相对脚本所在目录（仓库根目录）。
cd "$(dirname "$0")"

LOG_DIR="logs"
PID_FILE="$LOG_DIR/trade-web.pid"

STOP_DB=false
if [[ "${1:-}" == "--all" || "${1:-}" == "--with-db" ]]; then
  STOP_DB=true
fi

# 1. 停止 trade-web 进程（发送 SIGTERM，服务会优雅关闭）。
if [[ ! -f "$PID_FILE" ]]; then
  echo "未找到 PID 文件（$PID_FILE），trade-web 可能未在运行。"
else
  PID="$(cat "$PID_FILE")"
  if kill -0 "$PID" 2>/dev/null; then
    echo "==> 停止 trade-web (PID $PID)..."
    kill -TERM "$PID"
    # 优雅关闭最多等待 15 秒，超时则强制终止。
    stopped=false
    attempt=1
    while (( attempt <= 15 )); do
      if ! kill -0 "$PID" 2>/dev/null; then
        stopped=true
        break
      fi
      attempt=$((attempt + 1))
      sleep 1
    done
    if [[ "$stopped" != true ]]; then
      echo "进程未响应 SIGTERM，强制终止..." >&2
      kill -KILL "$PID" 2>/dev/null || true
    fi
    echo "trade-web 已停止"
  else
    echo "PID $PID 已不存在，清理 PID 文件。"
  fi
  rm -f "$PID_FILE"
fi

# 2. 可选：停止 PostgreSQL 容器（默认保留，方便下次快速启动）。
if $STOP_DB; then
  if ! command -v docker >/dev/null 2>&1; then
    echo "未找到 docker，无法停止 PostgreSQL 容器。" >&2
    exit 1
  fi
  echo "==> 停止 PostgreSQL 容器..."
  docker compose stop postgres
  echo "PostgreSQL 已停止"
fi
