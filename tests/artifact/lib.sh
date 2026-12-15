# tests/artifact/lib.sh —— 产物层共享断言。
#
# 与自测脚本(codesign-entitlements.test.sh)共用:自测跑的是**生产同一
# 份**函数,而不是复制一份逻辑再各改各的 —— 与 L3 夹具驱动生产命令
# 注册表同一道理。

# codesign_entitlements_ok <bundle> <logfile>:
# 断言 bundle 的签名里嵌有授权 blob。
#
# `codesign -d --entitlements :-` 把授权 plist 写到 stdout;签名里没有
# 授权时非零退出。封印校验(--verify --deep --strict)只验完整性,
# Entitlements 接线缺失验不出 —— 要到公证/App Store 审核才炸。输出为空
# (退出 0 但无内容)同样拒绝:那不是有效的授权 blob。
codesign_entitlements_ok() {
    local bundle="$1" log="$2"
    [ -n "$bundle" ] && [ -d "$bundle" ] && [ -n "$log" ] || return 1
    codesign -d --entitlements :- "$bundle" 2>/dev/null > "$log" || return 1
    [ -s "$log" ]
}

# installer_upgrade_ok <repo-root> <binary> <app-bundle>:
# 在隔离 HOME / prefix 中执行两次生产安装脚本，验证二进制与 .app 替换，
# 且第二次安装不会保留旧 bundle 中的陈旧文件。
installer_upgrade_ok() {
    local root="$1" bin_src="$2" app_src="$3"
    local tmp prefix app_dir
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-installer.XXXXXX") || return 1
    prefix="$tmp/bin"
    app_dir="$tmp/Applications"
    HOME="$tmp/home" bash "$root/scripts/install.sh" \
        --prefix="$prefix" --app-dir="$app_dir" >/dev/null || {
        rm -rf "$tmp"
        return 1
    }
    if ! cmp -s "$bin_src" "$prefix/zhuye-desktop"; then
        echo "已安装二进制与构建产物不一致"
        rm -rf "$tmp"
        return 1
    fi
    if ! cmp -s "$app_src/Contents/Info.plist" "$app_dir/ZhuYe.app/Contents/Info.plist"; then
        echo "已安装 .app 与构建产物不一致"
        rm -rf "$tmp"
        return 1
    fi
    printf 'stale\n' > "$app_dir/ZhuYe.app/stale-upgrade-marker"
    HOME="$tmp/home" bash "$root/scripts/install.sh" \
        --prefix="$prefix" --app-dir="$app_dir" >/dev/null || {
        rm -rf "$tmp"
        return 1
    }
    if [ -e "$app_dir/ZhuYe.app/stale-upgrade-marker" ]; then
        echo "重复安装保留了旧 bundle 文件"
        rm -rf "$tmp"
        return 1
    fi
    rm -rf "$tmp"
    echo "安装与覆盖升级往返通过"
}

# pe_machine_hex <pe_file>:
# 读取 Windows PE/COFF 头中的 Machine 机器码（输出 lowercase 0x8664 / 0x014c / 0xaa64）。
pe_machine_hex() {
    local file="$1"
    [ -s "$file" ] || return 1
    local mz lfanew_bytes lfanew pe_sig mach_bytes
    mz=$(od -An -v -tx1 -j 0 -N 2 "$file" 2>/dev/null | tr '\r\n\t' '   ' | xargs)
    [ "$mz" = "4d 5a" ] || return 1
    lfanew_bytes=$(od -An -v -tx1 -j 60 -N 4 "$file" 2>/dev/null | tr '\r\n\t' '   ' | xargs)
    set -- $lfanew_bytes
    [ "$#" -eq 4 ] || return 1
    lfanew=$(( 16#$1 + (16#$2 << 8) + (16#$3 << 16) + (16#$4 << 24) ))
    [ "$lfanew" -ge 64 ] || return 1
    pe_sig=$(od -An -v -tx1 -j "$lfanew" -N 4 "$file" 2>/dev/null | tr '\r\n\t' '   ' | xargs)
    [ "$pe_sig" = "50 45 00 00" ] || return 1
    mach_bytes=$(od -An -v -tx1 -j "$((lfanew + 4))" -N 2 "$file" 2>/dev/null | tr '\r\n\t' '   ' | xargs)
    set -- $mach_bytes
    [ "$#" -eq 2 ] || return 1
    printf '0x%02x%02x' "$((16#$2))" "$((16#$1))"
}

# pe_version_trim <text>:
# 裁剪 PowerShell 读出的 PE 版本号首尾空白。Inno Setup 编译器为版本资源字段
# 预留定长空间，短版本号会被填充尾随空格（setup 外壳 ProductVersion 实测
# "0.0.10" + 45 空格），不裁掉会与 Cargo.toml 版本误判不等。
pe_version_trim() {
    printf '%s' "$1" | tr -d '\r' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//'
}

# win_arch_from_name <filename>:
# 从产物文件名推导 Windows 目标架构（x64 / x86 / arm64），未知返回空。
win_arch_from_name() {
    local low
    low=$(printf '%s' "$(basename "$1")" | tr '[:upper:]' '[:lower:]')
    case "$low" in
        *_x64[-._]*|*_x86_64[-._]*)     echo "x64" ;;
        *_x86[-._]*|*_i686[-._]*)       echo "x86" ;;
        *_arm64[-._]*|*_aarch64[-._]*)  echo "arm64" ;;
        *)                              echo "" ;;
    esac
}

win_arch_to_pe_machine() {
    case "$1" in
        x64)   echo "0x8664" ;;
        x86)   echo "0x014c" ;;
        arm64) echo "0xaa64" ;;
        *)     return 1 ;;
    esac
}

win_arch_to_msi_template() {
    case "$1" in
        x64)   echo "x64" ;;
        x86)   echo "Intel" ;;
        arm64) echo "Arm64" ;;
        *)     return 1 ;;
    esac
}

# detect_windows_host_arch:
# 结合 RUNNER_ARCH / rustc -vV / PowerShell OSArchitecture / WOW64 环境变量识别真实 Windows 宿主架构，
# 避免 Windows ARM64 下运行于 x64 模拟层的 Git Bash（uname -m=x86_64）误判为 x64。
detect_windows_host_arch() {
    local runner_arch rust_host ps_arch raw
    runner_arch=$(printf '%s' "${RUNNER_ARCH:-}" | tr '[:upper:]' '[:lower:]')
    if [ "$runner_arch" = "arm64" ]; then
        echo "arm64"
        return 0
    fi
    if command -v rustc >/dev/null 2>&1; then
        rust_host=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' | head -n1 || true)
        case "$rust_host" in
            aarch64-pc-windows-*) echo "arm64"; return 0 ;;
            x86_64-pc-windows-*)  echo "x64"; return 0 ;;
        esac
    fi
    if command -v powershell.exe >/dev/null 2>&1; then
        ps_arch=$(powershell.exe -NoProfile -NonInteractive -Command '[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture' 2>/dev/null | tr -d '\r' | tr '[:upper:]' '[:lower:]' || true)
        case "$ps_arch" in
            arm64) echo "arm64"; return 0 ;;
            x64)   echo "x64"; return 0 ;;
        esac
    fi
    raw=$(printf '%s' "${PROCESSOR_ARCHITEW6432:-${PROCESSOR_ARCHITECTURE:-$(uname -m)}}" | tr '[:upper:]' '[:lower:]')
    case "$raw" in
        arm64|aarch64)  echo "arm64" ;;
        x86|i686|i586)  echo "x86" ;;
        *)              echo "x64" ;;
    esac
}

# windows_host_can_exec <target_arch>:
# 结合真实宿主能力判断当前 Windows 宿主机能否直接执行目标架构二进制（arm64 可跑 arm64 与 x64 模拟）。
windows_host_can_exec() {
    local target="$1"
    local host_arch
    host_arch="$(detect_windows_host_arch)"
    case "$target" in
        x86)   return 0 ;;
        x64)   [ "$host_arch" = "x64" ] || [ "$host_arch" = "arm64" ] ;;
        arm64) [ "$host_arch" = "arm64" ] ;;
        *)     return 0 ;;
    esac
}

# is_rosetta_linux:
# 检测当前是否运行在 Apple Rosetta 2 的 Linux 转译环境（Kiri VirtualApple VM 或 binfmt_misc rosetta）。
is_rosetta_linux() {
    local cpuinfo="${ZHUYE_PROC_CPUINFO:-/proc/cpuinfo}"
    local binfmt_rosetta="${ZHUYE_ROSETTA_BINFMT:-/proc/sys/fs/binfmt_misc/rosetta}"
    local rosetta_bin="${ZHUYE_ROSETTA_BIN:-/rosetta/rosetta}"
    [ -e "$binfmt_rosetta" ] && return 0
    [ -e "$rosetta_bin" ] && return 0
    if [ -r "$cpuinfo" ]; then
        if grep -qi 'VirtualApple' "$cpuinfo"; then
            return 0
        fi
        if [ "$(uname -m 2>/dev/null || true)" = "x86_64" ] \
            && grep -qiE 'CPU implementer[[:space:]]*:[[:space:]]*0x61|Apple' "$cpuinfo"; then
            return 0
        fi
    fi
    return 1
}

# appimage_extract_hit_enoexec <退出码> <日志文件>:
# 判断 --appimage-extract 是否因内核/Rosetta 2 拒绝 ELF 触发 ENOEXEC（含 glibc execvp 回退 sh 报 ELF 控制字节行）。
appimage_extract_hit_enoexec() {
    local rc="$1" log="$2"
    [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ] && [ -s "$log" ] || return 1
    LC_ALL=C grep -qaE 'Exec format error|cannot execute binary file|: 1: .*ELF' "$log"
}

# appimage_strip_type2_magic_for_rosetta <临时 AppImage 副本>:
# 校验文件头确为 64 位小端 ELF 且 e_ident[8..11] 含 Type-2 魔数 AI\x02，
# 仅在临时审计副本上将该 3 字节魔数清零，以便 Rosetta 2 执行真实自解压。
appimage_strip_type2_magic_for_rosetta() {
    local img="$1"
    [ -f "$img" ] || return 1
    python3 - "$img" <<'PY'
import sys

path = sys.argv[1]
with open(path, "r+b") as f:
    head = f.read(16)
    if len(head) < 16 or head[:4] != b"\x7fELF" or head[4] != 2 or head[5] != 1:
        sys.stderr.write("AppImage 非合法 64 位小端 ELF，拒绝 Rosetta 2 临时魔数剥离\n")
        sys.exit(1)
    if head[8:11] != b"AI\x02":
        sys.stderr.write("AppImage 缺少 Type-2 魔数 AI\\x02，拒绝 Rosetta 2 临时魔数剥离\n")
        sys.exit(1)
    f.seek(8)
    f.write(b"\x00\x00\x00")
PY
}
