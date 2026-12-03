#!/usr/bin/env bash
# 在 UTM Linux 来宾内安装纯 Rust GPUI L5 依赖。只安装 apt 系统库与 xvfb。
set -euo pipefail

if ! command -v sudo >/dev/null 2>&1; then
    echo '需要 sudo，请以具备 sudo 的普通用户运行' >&2
    exit 2
fi

sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    curl ca-certificates pkg-config build-essential \
    libssl-dev patchelf libpipewire-0.3-dev libasound2-dev \
    libgbm-dev libdrm-dev libegl-dev libwayland-dev \
    libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev \
    libvulkan-dev libgl1-mesa-dri mesa-vulkan-drivers xvfb xauth
