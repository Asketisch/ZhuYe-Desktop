#!/usr/bin/env bash
# 自测 Linux Type-2 AppImage 在原生与 Rosetta 2 环境下的校验与自解压行为。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
source "$ROOT/tests/artifact/lib.sh"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

copy_posix_tools_bin "$TMP/bin" \
    bash env echo mkdir rmdir rm cp mv cat grep sed awk wc tr head tail find od xargs basename dirname date touch chmod mktemp seq sleep ps kill file python3 || exit 1

cat > "$TMP/bin/uname" <<'SH'
#!/usr/bin/env bash
case "${1:-}" in
  -m) printf '%s\n' "${TEST_UNAME_M:-x86_64}" ;;
  *)  printf 'Linux\n' ;;
esac
SH
chmod +x "$TMP/bin/uname"

export PATH="$TMP/bin"
export TEST_UNAME_M="x86_64"
export ZHUYE_PROC_CPUINFO="$TMP/cpuinfo"
export ZHUYE_ROSETTA_BINFMT="$TMP/no-binfmt-rosetta"
export ZHUYE_ROSETTA_BIN="$TMP/no-rosetta-bin"
unset DISPLAY APPIMAGE_EXTRACT_RUNNER

# ── 1. Rosetta 2 环境识别单测 ──
printf 'vendor_id\t: GenuineIntel\n' > "$ZHUYE_PROC_CPUINFO"
(! is_rosetta_linux) || fail "Intel 宿主不应误判为 Rosetta 2"

printf 'vendor_id\t: VirtualApple\nmodel name\t: VirtualApple @ 2.50GHz\n' > "$ZHUYE_PROC_CPUINFO"
is_rosetta_linux || fail "VirtualApple 宿主应识别为 Rosetta 2"

printf 'CPU implementer\t: 0x61\n' > "$ZHUYE_PROC_CPUINFO"
TEST_UNAME_M="x86_64" is_rosetta_linux || fail "x86_64 下 Apple CPU implementer 应识别为 Rosetta 2"
(! TEST_UNAME_M="aarch64" is_rosetta_linux) || fail "原生 aarch64 下 Apple CPU implementer 不应判为 Rosetta 2"

printf 'vendor_id\t: GenuineIntel\n' > "$ZHUYE_PROC_CPUINFO"
touch "$ZHUYE_ROSETTA_BINFMT"
is_rosetta_linux || fail "存在 binfmt_misc/rosetta 时应识别为 Rosetta 2"
rm -f "$ZHUYE_ROSETTA_BINFMT"

# ── 2. ENOEXEC 错误日志识别单测 ──
python3 - "$TMP/enoexec.log" <<'PY'
import sys
with open(sys.argv[1], "wb") as f:
    f.write(b'./app.AppImage: 1: \x7fELF\x02\x01\x01AI\x02\x03: not found\n')
    f.write(b'./app.AppImage: 1: Syntax error: word unexpected (expecting ")")\n')
PY
appimage_extract_hit_enoexec 2 "$TMP/enoexec.log" || fail "应识别 glibc execvp 回退 dash 报 ELF 控制字节的 ENOEXEC"

printf 'bash: ./app.AppImage: cannot execute binary file: Exec format error\n' > "$TMP/bash-enoexec.log"
appimage_extract_hit_enoexec 126 "$TMP/bash-enoexec.log" || fail "应识别 bash Exec format error"

(! appimage_extract_hit_enoexec 124 "$TMP/bash-enoexec.log") || fail "超时退出码 124 不得按 ENOEXEC 处理"

printf 'squashfs open failed\n' > "$TMP/other-err.log"
(! appimage_extract_hit_enoexec 1 "$TMP/other-err.log") || fail "普通解压失败不得触发 Rosetta 2 回退"

# ── 3. Type-2 AI\x02 魔数校验与临时剥离单测 ──
write_fake_appimage() {
    local out="$1" magic="$2"
    mkdir -p "$(dirname "$out")"
    python3 - "$out" "$magic" <<'PY'
import sys

out, magic = sys.argv[1], sys.argv[2].encode("latin1")
assert len(magic) == 3
header = b"\x7fELF\x02\x01\x01\x00" + magic + b"\x00\x00\x00\x00\x00" + b"PAYLOAD"
with open(out, "wb") as f:
    f.write(header)
PY
    chmod +x "$out"
}

write_fake_appimage "$TMP/valid.AppImage" $'AI\x02'
appimage_strip_type2_magic_for_rosetta "$TMP/valid.AppImage" || fail "合法 Type-2 AppImage 临时剥离失败"
python3 - "$TMP/valid.AppImage" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
assert data[:8] == b"\x7fELF\x02\x01\x01\x00"
assert data[8:11] == b"\x00\x00\x00", data[8:11]
assert data[16:] == b"PAYLOAD"
PY

write_fake_appimage "$TMP/bad-magic.AppImage" 'BAD'
if appimage_strip_type2_magic_for_rosetta "$TMP/bad-magic.AppImage" 2>"$TMP/bad-magic.err"; then
    fail "缺少 AI\\x02 魔数的文件应被拒绝"
fi

printf 'not an elf\n' > "$TMP/non-elf.AppImage"
if appimage_strip_type2_magic_for_rosetta "$TMP/non-elf.AppImage" 2>"$TMP/non-elf.err"; then
    fail "非 ELF 文件应被拒绝"
fi

# ── 4. 端到端通过 tests/artifact/run.sh 验证原生拦截与 Rosetta 2 临时解包 ──
# 垫片 setsid 精确模拟 Rosetta 2 行为：含 AI\x02 时报 ELFAI rc=2；清零后解出合法 AppDir。
cat > "$TMP/bin/setsid" <<'SH'
#!/usr/bin/env bash
if [ "${1:-}" = "./app.AppImage" ] && [ "${2:-}" = "--appimage-extract" ]; then
    status="$(python3 - "./app.AppImage" <<'PY'
import sys
d = open(sys.argv[1], "rb").read(16)
if d[8:11] == b"AI\x02":
    print("ELFAI")
elif d[8:11] == b"\x00\x00\x00":
    print("OK")
else:
    print("BAD")
PY
)"
    case "$status" in
        ELFAI)
            python3 -c 'import sys; sys.stderr.buffer.write(b"./app.AppImage: 1: \x7fELF\x02\x01\x01AI\x02\x03: not found\n./app.AppImage: 1: Syntax error: word unexpected (expecting \")\")\n")'
            exit 2
            ;;
        OK)
            mkdir -p squashfs-root/usr/bin/cef
            printf '#!/usr/bin/env sh\nexit 0\n' > squashfs-root/AppRun
            chmod +x squashfs-root/AppRun
            printf '#!/usr/bin/env sh\nexit 0\n' > squashfs-root/usr/bin/zhuye-browser-host
            chmod +x squashfs-root/usr/bin/zhuye-browser-host
            printf 'libcef\n' > squashfs-root/usr/bin/cef/libcef.so
            printf 'icu\n' > squashfs-root/usr/bin/cef/icudtl.dat
            printf '{"cefOsr":true}\n' > squashfs-root/usr/bin/cef/runtime-meta.json
            printf '[Desktop Entry]\nExec=zhuye-desktop\n' > squashfs-root/zhuye-desktop.desktop
            exit 0
            ;;
        *)
            printf 'cannot execute binary file: Exec format error\n' >&2
            exit 126
            ;;
    esac
fi
exec "$@"
SH
chmod +x "$TMP/bin/setsid"

cat > "$TMP/bin/xvfb-run" <<'SH'
#!/usr/bin/env bash
if [ -n "${CEF_SMOKE_REPORT:-}" ]; then
    printf 'CEF %s mock ok\n' "${CEF_SMOKE_LABEL:-optimized}" >> "$CEF_SMOKE_REPORT"
fi
exit 0
SH
chmod +x "$TMP/bin/xvfb-run"

# 4a. 非 Rosetta 宿主遇到 ENOEXEC 不得绕过，必须 FAIL
DIST_A="$TMP/dist-a"
write_fake_appimage "$DIST_A/appimage/ZhuYe_0.1.0_x86_64.AppImage" $'AI\x02'
printf 'vendor_id\t: GenuineIntel\n' > "$ZHUYE_PROC_CPUINFO"
if DIST_DIR="$DIST_A" RESULT_DIR="$TMP/res-a" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=appimage GATE_STRICT=1 \
    bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-a.log" 2>&1; then
    fail "非 Rosetta 宿主上 --appimage-extract ENOEXEC 必须失败"
fi
grep -q $'^FAIL\t\.AppImage 深度校验(AppRun / \.desktop)' "$TMP/res-a/artifact.cases" || fail "非 Rosetta 失败未记录到 artifact.cases"

# 4b. Rosetta 2 宿主对合法 Type-2 AppImage 通过校验且不篡改原包
DIST_B="$TMP/dist-b"
ORIG_APPIMAGE="$DIST_B/appimage/ZhuYe_0.1.0_x86_64.AppImage"
write_fake_appimage "$ORIG_APPIMAGE" $'AI\x02'
printf 'vendor_id\t: VirtualApple\nmodel name\t: VirtualApple @ 2.50GHz\n' > "$ZHUYE_PROC_CPUINFO"
DIST_DIR="$DIST_B" RESULT_DIR="$TMP/res-b" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=appimage GATE_STRICT=1 \
    bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-b.log" 2>&1 \
    || { cat "$TMP/run-b.log" >&2; fail "Rosetta 2 宿主对合法 Type-2 AppImage 校验应通过"; }
grep -q $'^PASS\t\.AppImage 深度校验(AppRun / \.desktop)' "$TMP/res-b/artifact.cases" || fail "Rosetta 2 通过用例未记录"
python3 - "$ORIG_APPIMAGE" <<'PY'
import sys
head = open(sys.argv[1], "rb").read(16)
assert head[8:11] == b"AI\x02", f"原产物 AI\\x02 被意外改写: {head[8:11]!r}"
PY

# 4c. Rosetta 2 宿主遇到缺少 AI\x02 的损坏 ELF 仍必须 FAIL
DIST_C="$TMP/dist-c"
write_fake_appimage "$DIST_C/appimage/ZhuYe_0.1.0_x86_64.AppImage" 'BAD'
if DIST_DIR="$DIST_C" RESULT_DIR="$TMP/res-c" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=appimage GATE_STRICT=1 \
    bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-c.log" 2>&1; then
    fail "Rosetta 2 下缺少 AI\\x02 魔数的异常 ELF 不得通过"
fi
grep -q '缺少 Type-2 魔数' "$TMP/run-c.log" || fail "未输出缺少 Type-2 魔数诊断"

echo 'artifact-appimage.test.sh self-test: ok'
