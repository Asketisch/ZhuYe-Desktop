#!/usr/bin/env bash
# tests/e2e_gateway/run.sh —— 桌面端真实 IPC + HTTP/SSE 调用路径的离线门禁（零 token）。
#
# ## 定位
#
# 对齐上游 `zhuye-agent/tests/e2e_gateway/run.sh`：
# 使用无头 `desktop_ipc_bridge`（`zhuye_desktop_host::services` 纯 Rust 宿主机服务）
# 与本地 `ScriptedGateway`（真实 reqwest HTTP/SSE + OpenAI / Anthropic / Google 多方言），
# 零 token、零外网、零 GUI 窗口依赖地运行注册表内全部端到端场景，
# 并把每个场景的墙钟耗时写入 $RESULT_DIR/desktop-e2e-timing.log。
#
# 跑法：
#   bash tests/e2e_gateway/run.sh
#   bash tests/run_all.sh e2e-gateway
#
# 环境变量：
#   ZHUYE_DESKTOP_IPC_BIN  —— 预构建的 desktop_ipc_bridge 路径（可选，缺失则自动构建）
#   ZHUYE_E2E_SCENARIOS    —— 定向运行指定场景
#   ZHUYE_E2E_TIMEOUT      —— 单场景超时秒数（默认 150）
#   ZHUYE_E2E_KEEP=1       —— 保留临时工作目录与日志

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"

export ZHUYE_E2E_GATEWAY=1
export DESKTOP_E2E_SUITE_NAME="e2e-gateway"

exec bash "$ROOT/tests/live/desktop_e2e.sh"
