#!/usr/bin/env python3
"""desktop_e2e_run.py —— 桌面端无头全链路单场景执行器（由 desktop_e2e.sh 逐场景调用）。

一个场景一个独立进程（崩溃 / 超时互不牵连），通过 `--result` 交付结构化检查结果。

双轨模式：
- `--gateway`: 启动本地 `ScriptedGateway`（真实 reqwest HTTP/SSE wire，零 token）；
- 不带 `--gateway`: 连接 `desktop_e2e.toml` 中的真实外部模型端点运行。

退出码：0 = PASS；2 = SKIP；1 = FAIL。
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)
# 零复制复用 submodule 的 ScriptedGateway（tests/functional/gateway.py）。
sys.path.insert(0, os.path.join(REPO_ROOT, "zhuye-agent", "tests", "functional"))

import desktop_e2e_lib as lib  # noqa: E402
from desktop_e2e_scenarios import SCENARIOS  # noqa: E402


def finish(result: dict, path: str) -> int:
    with open(path, "x", encoding="utf-8") as f:
        json.dump(result, f, ensure_ascii=False, indent=2)
    print(json.dumps(result, ensure_ascii=False))
    return {"PASS": 0, "SKIP": 2}.get(result["status"], 1)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--scenario", required=True, help="场景名（见 desktop_e2e_scenarios）")
    ap.add_argument("--bin", required=True, help="desktop_ipc_bridge 可执行文件路径")
    ap.add_argument("--work", required=True, help="本场景的临时工作根（隔离 HOME / 工作区落此）")
    ap.add_argument("--toml", required=True, help="测试配置 TOML 路径")
    ap.add_argument("--result", required=True, help="结果 JSON 输出路径")
    ap.add_argument(
        "--gateway",
        action="store_true",
        help="离线网关轨（本地假 provider 按真实 HTTP/SSE wire 回放模型响应数据，零 token）",
    )
    args = ap.parse_args()

    if args.scenario not in SCENARIOS:
        print(f"未知场景:{args.scenario}(可用:{', '.join(sorted(SCENARIOS))})", file=sys.stderr)
        return 1

    scenario = SCENARIOS[args.scenario]
    if not args.gateway and os.environ.get('ZHUYE_LIVE') != '1':
        ap.error('实模型需显式设置 ZHUYE_LIVE=1')
    cfg = lib.load_config(args.toml, env={} if args.gateway else None)
    params = {**scenario.defaults, **(cfg.get("scenarios") or {}).get(args.scenario, {})}

    started = time.monotonic()
    result = {
        "scenario": scenario.name,
        "title": scenario.title,
        "status": "FAIL",
        "checks": [],
        "metrics": {},
        "session_id": None,
        "work": args.work,
        "elapsed_s": 0.0,
        "run_id": os.environ.get('ZHUYE_E2E_RUN_ID') or uuid.uuid4().hex,
        "seed": int(os.environ.get('ZHUYE_E2E_SEED', '42')),
        "gateway": args.gateway,
        "revision": subprocess.check_output(['git', '-C', REPO_ROOT, 'rev-parse', 'HEAD'], text=True).strip(),
        "gitlink": subprocess.check_output(['git', '-C', REPO_ROOT, 'rev-parse', 'HEAD:zhuye-agent'], text=True).strip(),
    }

    if not args.gateway and scenario.gateway_only:
        result["status"] = "SKIP"
        result["checks"] = [
            {
                "name": "真实模型适用性", "id": "真实模型适用性", "kind": "business",
                "status": "skip",
                "detail": "场景依赖本地网关确定性构造（小窗口压缩阈值 / HTTP 429 / SSE 断流 / 多方言 / stub-ssh），仅在网关模式运行",
            }
        ]
        result["elapsed_s"] = round(time.monotonic() - started, 3)
        return finish(result, args.result)

    cx = lib.DesktopCtx(scenario, cfg, params, args.work, args.bin, gateway=args.gateway)
    try:
        scenario.run(cx)
    except lib.UpstreamSkipped as e:
        cx.checks.skip("上游环境跳过", str(e))
    except lib.WaitTimeout as e:
        cx.checks.add("场景执行未超时", False, str(e))
    except lib.BridgeDied as e:
        cx.checks.add("desktop_ipc_bridge 进程存活到场景结束", False, str(e))
    except Exception as exc:
        cx.checks.add('场景执行无未捕获异常', False, f'{type(exc).__name__} {exc}' if args.gateway else type(exc).__name__)
    finally:
        result["session_id"] = next((a.session_id for a in cx.apps if a.session_id), None)
        cx.close_all()

    if not args.gateway:
        for item in cx.checks.items:
            item['detail'] = ''
    result["checks"] = cx.checks.items
    result["metrics"] = cx.metrics
    result["status"] = cx.checks.status
    result["elapsed_s"] = round(time.monotonic() - started, 3)
    return finish(result, args.result)


if __name__ == "__main__":
    sys.exit(main())
