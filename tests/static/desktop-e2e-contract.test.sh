#!/usr/bin/env bash
# desktop-e2e-contract.test.sh —— 无头桌面全链路 E2E 门禁与路由契约自测。
#
# 验证：
#   1. 默认无环境变量时 desktop_e2e.sh 安全跳过（不构建、不发网络请求）；
#   2. 场景注册表（14 组 / 59 场景）与配置模板 [scenarios.<name>] 严格 1:1 对齐；
#   3. run_all.sh e2e-gateway → e2e_gateway/run.sh → desktop_e2e.sh 路由、筛选、
#      严格模式、PASS/FAIL/SKIP 折叠、超时（124）与无产物崩溃处理契约。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }

# 防止外层 STRICT 或运行环境污染本自测断言。
export GATE_STRICT=0
unset ZHUYE_E2E_GATEWAY ZHUYE_LIVE ZHUYE_E2E_SCENARIOS ZHUYE_DESKTOP_IPC_BIN \
      ZHUYE_E2E_TOML ZHUYE_E2E_TIMEOUT ZHUYE_E2E_KEEP ZHUYE_E2E_AUTO_BUILD \
      DESKTOP_E2E_SUITE_NAME 2>/dev/null || true

# ── 1. 默认无门控变量时安全跳过 ─────────────────────────────────────────────
RESULT_DIR="$TMP/skip-res" bash "$ROOT/tests/live/desktop_e2e.sh" > "$TMP/skip.log" 2>&1 || {
    cat "$TMP/skip.log" >&2
    fail "默认无变量运行 desktop_e2e.sh 必须退出 0（跳过）"
}
grep -q '^status=skip$' "$TMP/skip-res/live-desktop-e2e.status" || fail "默认运行 status 应为 skip"
grep -q '^skipped=1$' "$TMP/skip-res/live-desktop-e2e.status" || fail "默认运行 skipped 应为 1"
grep -q '^failed=0$' "$TMP/skip-res/live-desktop-e2e.status" || fail "默认运行 failed 应为 0"

# ── 2. 场景注册表（14 组 / 59 场景）↔ example TOML 严格对齐 ─────────────────
python3 - "$ROOT" <<'PYEOF'
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
sys.path.insert(0, str(root / "tests" / "live"))
from desktop_e2e_scenarios import GROUPS, SCENARIOS

assert len(GROUPS) == 14, f"期望 14 组，实际 {len(GROUPS)}"
assert len(SCENARIOS) == 59, f"期望 59 场景，实际 {len(SCENARIOS)}"

grouped = [s.name for group in GROUPS.values() for s in group]
assert len(grouped) == len(set(grouped)) == 59, "组内存在重复或缺失场景"
assert set(grouped) == set(SCENARIOS.keys()), "GROUPS 与 SCENARIOS 集合不一致"

toml_text = (root / "tests" / "live" / "desktop_e2e.example.toml").read_text(encoding="utf-8")
toml_secs = re.findall(r"^\[scenarios\.([a-zA-Z0-9_]+)\]", toml_text, re.M)
assert len(toml_secs) == len(set(toml_secs)), "desktop_e2e.example.toml 存在重复 [scenarios.*] 段"
missing = sorted(set(SCENARIOS.keys()) - set(toml_secs))
extra = sorted(set(toml_secs) - set(SCENARIOS.keys()))
assert not missing and not extra, f"模板与注册表不一致: missing={missing}, extra={extra}"
PYEOF
[ $? -eq 0 ] || fail "场景注册表与示例配置对齐检查失败"

# ── 3. 隔离夹具验证 run_all.sh e2e-gateway 与结果折叠 ─────────────────────
FIXTURE="$TMP/repo"
mkdir -p "$FIXTURE/tests/live/desktop_e2e_scenarios" "$FIXTURE/tests/e2e_gateway"
cp "$ROOT/tests/run_all.sh" "$ROOT/tests/lib.sh" "$FIXTURE/tests/"
cp "$ROOT/tests/e2e_gateway/run.sh" "$FIXTURE/tests/e2e_gateway/"
cp "$ROOT/tests/live/desktop_e2e.sh" "$ROOT/tests/live/desktop_e2e.example.toml" "$FIXTURE/tests/live/"

# 仅声明两个占位场景 alpha / beta 以快速验证编排与折叠逻辑。
cat > "$FIXTURE/tests/live/desktop_e2e_scenarios/__init__.py" <<'PYEOF'
SCENARIOS = {
    "alpha": object(),
    "beta": object(),
}
PYEOF

cat > "$FIXTURE/tests/live/desktop_e2e_run.py" <<'PYEOF'
import argparse
import json
import os
import sys
from pathlib import Path

ap = argparse.ArgumentParser()
ap.add_argument("--scenario", required=True)
ap.add_argument("--bin", required=True)
ap.add_argument("--work", required=True)
ap.add_argument("--toml", required=True)
ap.add_argument("--result", required=True)
ap.add_argument("--gateway", action="store_true")
args = ap.parse_args()

mode = os.environ.get("FAKE_MODE", "pass")
out = Path(args.result)
out.parent.mkdir(parents=True, exist_ok=True)

if mode == "timeout" and args.scenario == "alpha":
    sys.exit(124)
if mode == "crash" and args.scenario == "alpha":
    sys.stderr.write("模拟未落盘崩溃\n")
    sys.exit(2)

if args.scenario == "alpha":
    checks = [
        {"name": "检查1", "status": "pass", "detail": "ok1"},
        {
            "name": "检查2",
            "status": "fail" if mode == "fail" else "pass",
            "detail": "bad" if mode == "fail" else "ok2",
        },
    ]
else:
    checks = [{"name": "唯一检查", "status": "pass", "detail": "okb"}]

out.write_text(json.dumps({"checks": checks}), encoding="utf-8")
sys.exit(1 if any(c["status"] == "fail" for c in checks) else 0)
PYEOF

cat > "$TMP/fake_bridge" <<'SH'
#!/usr/bin/env bash
exit 0
SH
chmod +x "$TMP/fake_bridge"

# 为其余门禁层补全最小目录与 git 仓库以满足 run_all.sh 的工作区状态探测。
for suite in static frontend backend artifact e2e live; do
    mkdir -p "$FIXTURE/tests/$suite"
    printf '#!/usr/bin/env bash\nsource "$(dirname "$0")/../lib.sh"\nsuite_begin "%s"\ntcase ok true\ntfinish\n' "$suite" \
        > "$FIXTURE/tests/$suite/run.sh"
done
git -C "$FIXTURE" init -q || fail "初始化夹具 git 失败"
git -C "$FIXTURE" add tests || fail "夹具 git add 失败"
git -C "$FIXTURE" -c user.name=Test -c user.email=test@example.invalid commit -qm fixture || fail "夹具提交失败"

run_gw() {
    local rdir="$1"
    shift
    env RESULT_DIR="$rdir" ZHUYE_DESKTOP_IPC_BIN="$TMP/fake_bridge" "$@" \
        bash "$FIXTURE/tests/run_all.sh" e2e-gateway > "$TMP/gw.log" 2>&1
}

# 3a) 全通过：2+1 = 3 passed，且不计入缺失其余 SUITE。
run_gw "$TMP/res-pass" FAKE_MODE=pass || { cat "$TMP/gw.log" >&2; fail "pass 模式应退出 0"; }
grep -q '^status=pass$' "$TMP/res-pass/e2e-gateway.status" || fail "pass 模式 status 应为 pass"
grep -q '^passed=3$' "$TMP/res-pass/e2e-gateway.status" || fail "pass 模式 passed 应为 3"
grep -q '^failed=0$' "$TMP/res-pass/e2e-gateway.status" || fail "pass 模式 failed 应为 0"
grep -q '^skipped=0$' "$TMP/res-pass/e2e-gateway.status" || fail "pass 模式 skipped 应为 0"
grep -q 'e2e-gateway' "$TMP/res-pass/release-review.md" || fail "汇总报告应包含 e2e-gateway"
[ -s "$TMP/res-pass/desktop-e2e-timing.log" ] || fail "网关套件应记录场景耗时"
grep -q $'^alpha\tok\t' "$TMP/res-pass/desktop-e2e-timing.log" || fail "耗时日志应包含 alpha"
grep -q $'^beta\tok\t' "$TMP/res-pass/desktop-e2e-timing.log" || fail "耗时日志应包含 beta"
grep -q '场景 alpha 耗时' "$TMP/gw.log" || fail "套件输出应打印场景耗时"

# 3b) 场景筛选：普通模式通过并记 beta 为 SKIP；GATE_STRICT=1 必须拒绝跳过。
run_gw "$TMP/res-filter" ZHUYE_E2E_SCENARIOS="alpha" FAKE_MODE=pass || {
    cat "$TMP/gw.log" >&2
    fail "筛选场景普通模式应退出 0"
}
grep -q '^passed=2$' "$TMP/res-filter/e2e-gateway.status" || fail "筛选模式 passed 应为 2"
grep -q '^skipped=1$' "$TMP/res-filter/e2e-gateway.status" || fail "筛选模式 skipped 应为 1"
grep -q $'^SKIP\tbeta\t' "$TMP/res-filter/e2e-gateway.cases" || fail "未选中的 beta 应记为 SKIP"
if env GATE_STRICT=1 ZHUYE_E2E_SCENARIOS="alpha" FAKE_MODE=pass \
    RESULT_DIR="$TMP/res-filter-strict" ZHUYE_DESKTOP_IPC_BIN="$TMP/fake_bridge" \
    bash "$FIXTURE/tests/run_all.sh" e2e-gateway > "$TMP/gw-strict.log" 2>&1
then
    fail "GATE_STRICT=1 必须拒绝场景筛选造成的跳过"
fi

# 3c) 失败折叠：alpha 检查 2 失败 → failed=1 且整体非 0。
if run_gw "$TMP/res-fail" FAKE_MODE=fail; then fail "fail 模式必须退出非 0"; fi
grep -q '^status=fail$' "$TMP/res-fail/e2e-gateway.status" || fail "fail 模式 status 应为 fail"
grep -q '^failed=1$' "$TMP/res-fail/e2e-gateway.status" || fail "fail 模式 failed 应为 1"

# 3d) 超时折叠：rc=124 → FAIL 且标明超时。
if run_gw "$TMP/res-timeout" FAKE_MODE=timeout; then fail "timeout(124) 模式必须退出非 0"; fi
grep -q '^status=fail$' "$TMP/res-timeout/e2e-gateway.status" || fail "timeout 模式 status 应为 fail"
grep -q $'^FAIL\talpha · 场景执行未超时' "$TMP/res-timeout/e2e-gateway.cases" || fail "timeout 应记录场景未超时失败项"

# 3e) 崩溃无 result.json：rc!=0 且无产物 → FAIL。
if run_gw "$TMP/res-crash" FAKE_MODE=crash; then fail "crash 模式必须退出非 0"; fi
grep -q '^status=fail$' "$TMP/res-crash/e2e-gateway.status" || fail "crash 模式 status 应为 fail"
grep -q $'^FAIL\talpha · 场景执行器正常产出结果' "$TMP/res-crash/e2e-gateway.cases" || fail "crash 应记录无产出失败项"

# 3f) 并行执行(ZHUYE_E2E_JOBS=2)：结果汇总顺序与计数保持与串行一致。
run_gw "$TMP/res-parallel" ZHUYE_E2E_JOBS=2 FAKE_MODE=pass || { cat "$TMP/gw.log" >&2; fail "并行 pass 模式应退出 0"; }
grep -q '^status=pass$' "$TMP/res-parallel/e2e-gateway.status" || fail "并行 pass 模式 status 应为 pass"
grep -q '^passed=3$' "$TMP/res-parallel/e2e-gateway.status" || fail "并行 pass 模式 passed 应为 3"
diff -u "$TMP/res-pass/e2e-gateway.cases" "$TMP/res-parallel/e2e-gateway.cases" || fail "并行模式用例输出顺序与串行不一致"

echo "desktop-e2e-contract.test.sh self-test: ok"
