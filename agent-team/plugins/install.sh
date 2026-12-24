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
  agent-team/plugins/install.sh claude-code [目标目录，须以 /team 结尾，默认 ~/.claude/skills/team]
  agent-team/plugins/install.sh deepseek-harness [profile 名称，默认 web]
  agent-team/plugins/install.sh pi
EOF
}

warn_runtime_dependencies() {
  if ! command -v opencode >/dev/null 2>&1 && ! command -v codex >/dev/null 2>&1; then
    echo "警告: 本机未找到 opencode 或 codex；teamctl 角色会话需要 agent-team/config/tools/ 中的至少一个工具适配器。" >&2
  fi
}

case "$HARNESS" in
  opencode)
    PROJECT_DIR="${ARG:-$PWD}"
    for CONFIG in \
      "$PROJECT_DIR/opencode.json" \
      "$PROJECT_DIR/opencode.jsonc" \
      "$PROJECT_DIR/.opencode/opencode.json" \
      "$PROJECT_DIR/.opencode/opencode.jsonc"; do
      if [ -f "$CONFIG" ] && grep -q 'agent-team/plugins/opencode' "$CONFIG"; then
        echo "OpenCode 已在 $CONFIG 中引用本地插件，无需复制。"
        echo "在 OpenCode 中运行 /reload 后使用: /team <需求>"
        exit 0
      fi
    done
    TARGET="$PROJECT_DIR/.opencode/plugins/agents-team"
    if [ -e "$TARGET" ] && ! grep -q '"name"[[:space:]]*:[[:space:]]*"opencode-agents-team"' "$TARGET/package.json" 2>/dev/null; then
      echo "目标目录已存在且不是 opencode-agents-team 插件，拒绝覆盖: $TARGET" >&2
      exit 1
    fi
    mkdir -p "$PROJECT_DIR/.opencode/plugins"
    rm -rf "$TARGET"
    cp -R "$SCRIPT_DIR/opencode" "$TARGET"
    echo "OpenCode 插件已安装到 $TARGET"
    echo "在 OpenCode 中运行 /reload 后使用: /team <需求>"
    warn_runtime_dependencies
    ;;
  codex)
    command -v codex >/dev/null || { echo "未找到 codex CLI" >&2; exit 1; }
    MARKETPLACE="$SCRIPT_DIR/codex"
    if ! codex plugin marketplace list 2>/dev/null | grep -Fq "$MARKETPLACE"; then
      codex plugin marketplace add "$MARKETPLACE"
    fi
    codex plugin add agents-team@tradex-agents-team
    echo "Codex 插件已安装。在新线程中使用: \$team <需求>"
    warn_runtime_dependencies
    ;;
  claude-code)
    TARGET="${ARG:-$HOME/.claude/skills/team}"
    case "$TARGET" in
      */team) ;;
      *)
        echo "claude-code 安装目录必须以 /team 结尾，避免覆盖其他目录: $TARGET" >&2
        exit 1
        ;;
    esac
    if [ -e "$TARGET" ]; then
      if [ -f "$TARGET/.claude-plugin/plugin.json" ] && grep -q '"name"[[:space:]]*:[[:space:]]*"agents-team"' "$TARGET/.claude-plugin/plugin.json"; then
        rm -rf "$TARGET"
      else
        echo "目标目录已存在且不是 agents-team 插件，拒绝覆盖: $TARGET" >&2
        exit 1
      fi
    fi
    mkdir -p "$(dirname "$TARGET")"
    cp -R "$SCRIPT_DIR/claude-code" "$TARGET"
    echo "Claude Code 插件已安装到 $TARGET（skills-directory plugin）"
    echo "使用 /reload-plugins 或重启后调用: /team <需求>（也可用 /agents-team:team）"
    warn_runtime_dependencies
    ;;
  deepseek-harness)
    command -v dsh >/dev/null || { echo "未找到 dsh CLI" >&2; exit 1; }
    PROFILE="${ARG:-web}"
    dsh plugin --profile "$PROFILE" add "$SCRIPT_DIR/deepseek-harness"
    echo "DeepSeek Harness 插件已安装到 profile: $PROFILE"
    echo "重启 dsh 后使用: /team <需求>"
    warn_runtime_dependencies
    ;;
  pi)
    command -v pi >/dev/null || { echo "未找到 pi CLI" >&2; exit 1; }
    pi install "$SCRIPT_DIR/pi"
    echo "Pi 插件已安装。在 Pi 中使用: /team <需求>"
    warn_runtime_dependencies
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac
