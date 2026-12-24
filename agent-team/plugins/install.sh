#!/usr/bin/env bash
# 安装 Tradex Agents Team 插件到指定 harness。
# 用法: agent-team/plugins/install.sh <opencode|codex|claude-code|deepseek-harness|pi> [目标目录/配置]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARNESS="${1:-}"
ARG="${2:-}"

usage() {
  cat <<'EOF'
用法:
  agent-team/plugins/install.sh opencode [项目目录]
  agent-team/plugins/install.sh codex
  agent-team/plugins/install.sh claude-code [用户级或项目级目标目录]
  agent-team/plugins/install.sh deepseek-harness [profile 名称，默认 web]
  agent-team/plugins/install.sh pi
EOF
}

case "$HARNESS" in
  opencode)
    PROJECT_DIR="${ARG:-$PWD}"
    mkdir -p "$PROJECT_DIR/.opencode/plugins"
    rm -rf "$PROJECT_DIR/.opencode/plugins/agents-team"
    cp -R "$SCRIPT_DIR/opencode" "$PROJECT_DIR/.opencode/plugins/agents-team"
    echo "OpenCode 插件已安装到 $PROJECT_DIR/.opencode/plugins/agents-team"
    echo "在 OpenCode 中运行 /reload 后使用: /team <需求>"
    ;;
  codex)
    command -v codex >/dev/null || { echo "未找到 codex CLI" >&2; exit 1; }
    MARKETPLACE="$SCRIPT_DIR/codex"
    codex plugin marketplace add "$MARKETPLACE" >/dev/null 2>&1 || true
    codex plugin add agents-team@tradex-agents-team
    echo "Codex 插件已安装。在新线程中使用: \$team <需求>"
    ;;
  claude-code)
    TARGET="${ARG:-$HOME/.claude/skills/agents-team}"
    mkdir -p "$(dirname "$TARGET")"
    rm -rf "$TARGET"
    cp -R "$SCRIPT_DIR/claude-code" "$TARGET"
    echo "Claude Code 插件已安装到 $TARGET"
    echo "重启或 /reload-plugins 后使用: /agents-team:team <需求>"
    ;;
  deepseek-harness)
    command -v dsh >/dev/null || { echo "未找到 dsh CLI" >&2; exit 1; }
    PROFILE="${ARG:-web}"
    dsh plugin --profile "$PROFILE" add "$SCRIPT_DIR/deepseek-harness"
    echo "DeepSeek Harness 插件已安装到 profile: $PROFILE"
    echo "重启 dsh 后使用: /team <需求>"
    ;;
  pi)
    command -v pi >/dev/null || { echo "未找到 pi CLI" >&2; exit 1; }
    pi install "$SCRIPT_DIR/pi"
    echo "Pi 插件已安装。在 Pi 中使用: /team <需求>"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac
