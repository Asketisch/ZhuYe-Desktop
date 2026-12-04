#!/usr/bin/env bash
# gen-update-keys.sh —— 生成应用自更新（OTA）的 minisign 密钥对。
#
# 用法：
#   bash scripts/gen-update-keys.sh
#   bash scripts/gen-update-keys.sh --help

set -euo pipefail

KEY_PATH="${ZHUYE_UPDATE_KEY_PATH:-$HOME/.zhuye/zhuye-updater.key}"

case "${1:-}" in
  -h|--help)
    cat <<EOF
用法: bash scripts/gen-update-keys.sh

环境变量:
  ZHUYE_UPDATE_KEY_PATH   私钥输出路径（默认 ~/.zhuye/zhuye-updater.key）
EOF
    exit 0 ;;
esac

if [ -f "$KEY_PATH" ]; then
  echo "私钥已存在: $KEY_PATH" >&2
  exit 1
fi

command -v minisign >/dev/null 2>&1 || {
  echo "缺少 minisign CLI（macOS 可执行 brew install minisign 安装）" >&2
  exit 1
}

mkdir -p "$(dirname "$KEY_PATH")"
minisign -G -p "${KEY_PATH}.pub" -s "$KEY_PATH"

echo ""
echo "公钥 (${KEY_PATH}.pub)："
cat "${KEY_PATH}.pub"
echo ""
echo "请安全备份私钥 ${KEY_PATH}，勿提交入库。"
