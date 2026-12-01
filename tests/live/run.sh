#!/usr/bin/env bash
# tests/live/run.sh —— 实模型演练层(发布门禁 L6)。
#
# ## 这一层测什么
#
# L2(GPUI 前端行为层)和 L3(真后端能力层)在无网条件下运行;这一层通过无头
# `desktop_ipc_bridge`（驱动纯 Rust 宿主机 `zhuye_desktop_host::services` +
# `AgentThread`）接通真实免费/外部模型 HTTP/SSE 端点，验证全链路协议形状。
#
# ## 默认跳过
#
# 未设 `ZHUYE_LIVE=1` 时整层 SKIP —— 不发起任何网络请求。
#
# 跑法:
#   ZHUYE_LIVE=1 bash tests/run_all.sh live

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

cd "$ROOT"

if [ "${ZHUYE_LIVE:-}" != "1" ]; then
    suite_begin "live"
    tskip "实模型演练层" "未设 ZHUYE_LIVE=1 —— 默认不发网络请求"
    tfinish
    exit 0
fi

export DESKTOP_E2E_SUITE_NAME="live"
exec bash "$HERE/desktop_e2e.sh"
