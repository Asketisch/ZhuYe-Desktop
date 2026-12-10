#!/usr/bin/env bash
# 自测 Windows PE COFF 机器码校验与 L4 产物脚本对 x64 / x86 / arm64 的处理（含交叉产物无 SKIP 放行与错配拦截）。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
source "$ROOT/tests/artifact/lib.sh"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

# 构造最小合法 PE/COFF 文件头：MZ + offset 0x3c 指向 0x40 + "PE\0\0" + 2 字节 little-endian Machine
write_fake_pe() {
    local out="$1" mach_lo="$2" mach_hi="$3" marker="${4:-}"
    mkdir -p "$(dirname "$out")"
    : > "$out"
    printf '%b' '\x4d\x5a' >> "$out"
    local i=2
    while [ "$i" -lt 60 ]; do
        printf '%b' '\x00' >> "$out"
        i=$((i + 1))
    done
    printf '%b' '\x40\x00\x00\x00' >> "$out"
    printf '%b' "\x50\x45\x00\x00${mach_lo}${mach_hi}" >> "$out"
    [ -n "$marker" ] && printf '%s\n' "$marker" >> "$out"
}

# 1. 验证文件名架构推导不会将 _x86_64 误识别为 x86
[ "$(win_arch_from_name "ZhuYe_0.0.10_x86_64-setup.exe")" = "x64" ] || fail "x86_64 文件名推导失败"
[ "$(win_arch_from_name "ZhuYe_0.0.10_x64-setup.exe")" = "x64" ] || fail "x64 文件名推导失败"
[ "$(win_arch_from_name "ZhuYe_0.0.10_x86-setup.exe")" = "x86" ] || fail "x86 文件名推导失败"
[ "$(win_arch_from_name "ZhuYe_0.0.10_arm64-setup.exe")" = "arm64" ] || fail "arm64 文件名推导失败"

# 2. 模拟 Windows x64 宿主环境，使用隔离 PATH（不含 powershell，避免在 Windows 宿主机直接执行 70B 伪造 PE）
# echo 不是 shell 内建的外部副本：pe_machine_hex 的 xargs 默认命令就是 echo，
# 隔离 PATH 里没有它时 GNU/BSD xargs 都会报 echo: No such file or directory。
copy_posix_tools_bin "$TMP/bin" \
    bash env echo mkdir rmdir rm cp mv cat grep sed awk wc tr head tail find od xargs basename dirname date touch chmod mktemp seq sleep ps kill || exit 1
cat > "$TMP/bin/uname" <<'SH'
#!/usr/bin/env bash
case "${1:-}" in
  -m) printf 'x86_64\n' ;;
  *)  printf 'MINGW64_NT-10.0\n' ;;
esac
SH
chmod +x "$TMP/bin/uname"

export PATH="$TMP/bin"
export PROCESSOR_ARCHITECTURE="AMD64"
unset PROCESSOR_ARCHITEW6432

run_arch_fixture() {
    local arch="$1" lo="$2" hi="$3" expected_mach="$4"
    local tdir="$TMP/rel-${arch}"
    local bdir="$tdir/bundle"
    local rdir="$TMP/results-${arch}"
    write_fake_pe "$tdir/zhuye-desktop.exe" "$lo" "$hi"
    # Inno Setup 安装包外壳自身固定为 32 位存根，内部封装对应架构的主二进制
    write_fake_pe "$bdir/setup/ZhuYe_0.0.10_${arch}-setup.exe" '\x4c' '\x01' "Inno Setup Setup Data"
    write_fake_pe "$bdir/exe/ZhuYe_0.0.10_${arch}.exe" "$lo" "$hi"
    chmod +x "$tdir/zhuye-desktop.exe" "$bdir/exe/ZhuYe_0.0.10_${arch}.exe"

    [ "$(pe_machine_hex "$tdir/zhuye-desktop.exe")" = "$expected_mach" ] || fail "${arch} pe_machine_hex 解析异常"

    DIST_DIR="$bdir" RESULT_DIR="$rdir" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=setup,exe GATE_STRICT=1 \
        bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-${arch}.log" 2>&1 \
        || { cat "$TMP/run-${arch}.log" >&2; fail "${arch} 匹配夹具应在 GATE_STRICT=1 下通过"; }
    if grep -q $'^SKIP\t' "$rdir/artifact.cases"; then
        cat "$rdir/artifact.cases" >&2
        fail "${arch} 不应产生任何 SKIP 用例"
    fi
}

run_arch_fixture x64 '\x64' '\x86' '0x8664'
run_arch_fixture arm64 '\x64' '\xaa' '0xaa64'

# 2a. 模拟 Windows ARM64 原生 runner 上 Git Bash 跑在 x64 模拟层（uname -m=x86_64, PROCESSOR_ARCHITECTURE=AMD64, RUNNER_ARCH=ARM64）
RUNNER_ARCH=ARM64 windows_host_can_exec arm64 || fail "RUNNER_ARCH=ARM64 时应识别为 arm64 宿主可执行 arm64"
RUNNER_ARCH=ARM64 windows_host_can_exec x64 || fail "RUNNER_ARCH=ARM64 时应兼容执行 x64"
(! RUNNER_ARCH='' windows_host_can_exec arm64) || fail "x64 宿主不应判定可执行 arm64"

# 2b. Inno Setup 会把版本资源字段填充尾随空格（定长占位），版本比较前必须裁剪
[ "$(pe_version_trim $'0.0.10\r\n                                             ')" = "0.0.10" ] \
    || fail "PE 版本尾随空白裁剪失败"
[ "$(pe_version_trim '  0.0.10 ')" = "0.0.10" ] || fail "PE 版本首尾空白裁剪失败"
[ "$(pe_version_trim '')" = "" ] || fail "空版本裁剪异常"

# 3. 架构错配必须被硬拦截（例如 _arm64-setup.exe 配了 x86 二进制）
MISMATCH_DIR="$TMP/rel-mismatch"
write_fake_pe "$MISMATCH_DIR/zhuye-desktop.exe" '\x4c' '\x01'
write_fake_pe "$MISMATCH_DIR/bundle/setup/ZhuYe_0.0.10_arm64-setup.exe" '\x4c' '\x01' "Inno Setup Setup Data"
if DIST_DIR="$MISMATCH_DIR/bundle" RESULT_DIR="$TMP/results-mismatch" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=setup \
    bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-mismatch.log" 2>&1; then
    fail "setup 与 release 二进制架构错配必须失败"
fi
grep -q 'PE Machine=0x014c' "$TMP/run-mismatch.log" || fail "架构错配日志未指明 PE Machine 差异"

# 4. 便携 exe 机器码错配也必须被拦截
MISMATCH_EXE_DIR="$TMP/rel-mismatch-exe/bundle"
write_fake_pe "$MISMATCH_EXE_DIR/exe/ZhuYe_0.0.10_arm64.exe" '\x64' '\x86'
if DIST_DIR="$MISMATCH_EXE_DIR" RESULT_DIR="$TMP/results-mismatch-exe" ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=exe \
    bash "$ROOT/tests/artifact/run.sh" > "$TMP/run-mismatch-exe.log" 2>&1; then
    fail "exe 机器码错配必须失败"
fi
grep -q 'PE Machine=0x8664' "$TMP/run-mismatch-exe.log" || fail "exe 错配日志未指明 PE Machine 差异"

echo 'artifact-windows-pe.test.sh self-test: ok'