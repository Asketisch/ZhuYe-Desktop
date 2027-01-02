#!/usr/bin/env python3
"""长稳与资源任务：尚未建立实测基线时显式报告 pending，不冒充通过。"""
from __future__ import annotations

import argparse
import json
import sys


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", default=None, help="预留报告目录，当前仅输出结论")
    parser.parse_args(argv)
    report = {
        "suite": "stress",
        "verdict": "pending",
        "reason": "长稳与资源基线尚未建立：需在目标平台实测首包与收尾耗时、内存趋势、句柄与子进程回落后再启用",
    }
    print(json.dumps(report, ensure_ascii=False))
    return 2


if __name__ == "__main__":
    sys.exit(main())
