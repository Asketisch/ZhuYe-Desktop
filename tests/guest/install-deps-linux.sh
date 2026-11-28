#!/usr/bin/env bash
# 在 UTM Linux 来宾内安装 L5 依赖。只安装 apt 包与 npm 工具，不改动桌面环境。
set -euo pipefail

if ! command -v sudo >/dev/null 2>&1; then
    echo '需要 sudo，请以具备 sudo 的普通用户运行' >&2
    exit 2
fi

sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y \
    curl ca-certificates \
    webkit2gtk-driver tauri-driver xvfb-run \
    build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev

if ! command -v node >/dev/null 2>&1; then
    curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
    sudo apt-get install -y nodejs
fi

sudo npm install -g pnpm@10
pnpm --version

