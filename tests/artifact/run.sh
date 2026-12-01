#!/usr/bin/env bash
# tests/artifact/run.sh —— 发布产物审查层(发布门禁 L4)。
#
# 这一层不看源码,看**真正要发出去的东西**:
#   - bundle 是否存在(按平台找 .app / .deb / .AppImage / .msi);
#   - macOS .app 的 Info.plist 键是否齐、版本是否与 Cargo.toml 一致;
#   - 原生 GPUI 资源(.icns / 可执行文件)是否完备;
#   - bundle 里有没有开发残留(.DS_Store / sourcemap / node_modules);
#   - macOS 签名封印是否可校验(散装 .app + 挂载 DMG 验里面那份 .app ——
#     后者才是真正发出去的形态);
#   - Linux .deb 深度解包(usr/bin 可执行 / .desktop(Exec) / 图标 /
#     control 版本)与 .AppImage 解包(AppRun / .desktop);
#   - Windows .msi 管理映像解包(exe 存在 + ProductVersion);
#   - 启动冒烟(二进制真的能起来,8-10s 内不崩)—— 默认关,
#     CI 或 ARTIFACT_LAUNCH_SMOKE=1 时启用(本机跑会弹真窗口)。
#
# 产物缺失时整层 SKIP(不算失败)—— 本地跑门禁常常还没构建。
# 要强制要求产物存在:ARTIFACT_REQUIRED=1 ./tests/run_all.sh artifact
#
# 退出码 0 = 全部通过。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/lib.sh"

cd "$ROOT"

# 交叉编译(macos-x86_64 在 arm64 runner 上 --target)时 DIST_DIR 指向
# target/<triple>/release/bundle,其上一级就是该目标的 release 目录 ——
# 安装链测试(二进制 + .app 来源)必须与产物同源,不能写死宿主
# target/release(否则 x86_64 job 上 install.sh 直接「binary not found」)。
RELEASE_DIR="$(dirname "$DIST_DIR")"

suite_begin "artifact"

PLATFORM="$(uname -s)"

# 发布矩阵提供预期类型时，每个类型必须恰有一个当前目标产物。
check_expected_artifacts() {
    local item dir pattern kind count seen=","
    local IFS=','
    case "$ARTIFACT_EXPECTED" in ,*|*,|*,,*) echo "预期产物清单格式无效"; return 1 ;; esac
    for item in $ARTIFACT_EXPECTED; do
        case "$seen" in *",$item,"*) echo "重复产物类型:$item"; return 1 ;; esac
        seen="$seen$item,"
        case "$PLATFORM:$item" in
            Darwin:app) dir=macos; pattern='*.app'; kind=d ;;
            Darwin:dmg) dir=dmg; pattern='*.dmg'; kind=f ;;
            Linux:deb) dir=deb; pattern='*.deb'; kind=f ;;
            Linux:appimage) dir=appimage; pattern='*.AppImage'; kind=f ;;
            MINGW*:msi|MSYS*:msi|CYGWIN*:msi) dir=msi; pattern='*.msi'; kind=f ;;
            MINGW*:exe|MSYS*:exe|CYGWIN*:exe) dir=exe; pattern='*.exe'; kind=f ;;
            *) echo "不支持的平台或产物类型:$PLATFORM/$item"; return 1 ;;
        esac
        count=$(find "$DIST_DIR/$dir" -maxdepth 1 -type "$kind" -name "$pattern" 2>/dev/null | wc -l | tr -d ' ')
        if [ "$count" != 1 ]; then
            echo "$item 预期恰好一个，实际 $count 个($DIST_DIR/$dir)"
            return 1
        fi
    done
    [ "$seen" != ',' ] || { echo "预期产物清单为空"; return 1; }
    echo "预期产物齐全且唯一:$ARTIFACT_EXPECTED"
}

if [ -n "${ARTIFACT_EXPECTED:-}" ]; then
    if ! tcase "预期发布产物齐全且唯一" check_expected_artifacts; then
        tfinish
        exit 1
    fi
fi

# ── 0. 定位产物 ───────────────────────────────────────────────────────────
APP_BUNDLE=""
DEB_FILE=""
APPIMAGE_FILE=""
MSI_FILE=""
EXE_FILE=""
case "$PLATFORM" in
    Darwin)
        APP_BUNDLE=$(find "$DIST_DIR/macos" -maxdepth 1 -type d -name '*.app' 2>/dev/null | head -1)
        ;;
    Linux)
        DEB_FILE=$(find "$DIST_DIR/deb" -maxdepth 1 -type f -name '*.deb' 2>/dev/null | head -1)
        APPIMAGE_FILE=$(find "$DIST_DIR/appimage" -maxdepth 1 -type f -name '*.AppImage' 2>/dev/null | head -1)
        ;;
    MINGW* | MSYS* | CYGWIN*)
        MSI_FILE=$(find "$DIST_DIR/msi" -maxdepth 1 -type f -name '*.msi' 2>/dev/null | head -1)
        EXE_FILE=$(find "$DIST_DIR/exe" -maxdepth 1 -type f -name '*.exe' 2>/dev/null | head -1)
        ;;
esac

FOUND_ANY=""
[ -n "$APP_BUNDLE" ] && FOUND_ANY=1
[ -n "$DEB_FILE" ] && FOUND_ANY=1
[ -n "$APPIMAGE_FILE" ] && FOUND_ANY=1
[ -n "$MSI_FILE" ] && FOUND_ANY=1
[ -n "$EXE_FILE" ] && FOUND_ANY=1

workspace_pkg_version() {
    awk '
        /^\[workspace\.package\]/ { in_sec=1; next }
        /^\[/ { in_sec=0 }
        in_sec && /^version[[:space:]]*=/ {
            sub(/^[^"]*"/, "")
            sub(/".*$/, "")
            print
            exit
        }
    ' "$ROOT/Cargo.toml"
}

if [ -z "$FOUND_ANY" ]; then
    if [ "${ARTIFACT_REQUIRED:-0}" = "1" ]; then
        tcase "发布产物存在" false
        echo "         │ 提示:先执行 bash scripts/build.sh"
    else
        tskip "artifact" "未找到发布产物($DIST_DIR 下无本平台 bundle);先跑 bash scripts/build.sh"
    fi
    tfinish
    exit $?
fi

# ── 0.5 读取 .app 的真实可执行文件名 ─────────────────────────────────────
# 可执行文件名**不等于**产品名 —— 它取自 Cargo 的 bin 名(本项目是
# `zhuye-desktop`),权威来源是 Info.plist 的 CFBundleExecutable。
# 顺带这本身就是一条审查:plist 声明的名字必须真有那个文件。
app_executable() {
    local bundle="$1"
    local plist="$bundle/Contents/Info.plist"
    [ -f "$plist" ] || return 1
    local name
    name=$(/usr/libexec/PlistBuddy -c "Print :CFBundleExecutable" "$plist" 2>/dev/null) \
        || name=$(sed -n 's:.*<key>CFBundleExecutable</key>.*<string>\(.*\)</string>.*:\1:p' "$plist" | head -1)
    [ -n "$name" ] || return 1
    printf '%s' "$bundle/Contents/MacOS/$name"
}

# ── 1. 纯 Rust GPUI 原生资源与可执行文件完备 ────────────────────────────
check_gpui_native_bundle() {
    if [ -n "$APP_BUNDLE" ]; then
        local binary=""
        binary=$(app_executable "$APP_BUNDLE" || true)
        [ -n "$binary" ] && [ -x "$binary" ] || {
            echo "缺少可执行主二进制:$binary"
            return 1
        }
        [ -s "$APP_BUNDLE/Contents/Resources/AppIcon.icns" ] || {
            echo "macOS .app 缺少 Contents/Resources/AppIcon.icns"
            return 1
        }
        if ! grep -a -q -F -- "zhuye" "$binary"; then
            echo "二进制里未找到预期 zhuye 原生符号"
            return 1
        fi
        echo "纯 Rust GPUI 原生 bundle 完备($(basename "$binary"),含 AppIcon.icns)"
        return 0
    fi
    echo "非 macOS bundle 将在后续包内容检查中校验主二进制与图标"
    return 0
}
tcase "纯 Rust GPUI 原生资源与可执行文件完备" check_gpui_native_bundle

# ── 2. macOS:.app 结构与 Info.plist ──────────────────────────────────────
if [ -n "$APP_BUNDLE" ]; then
    check_app_layout() {
        local exe
        exe=$(app_executable "$APP_BUNDLE" || true)
        if [ -z "$exe" ]; then
            echo "Info.plist 读不出 CFBundleExecutable"
            return 1
        fi
        if [ ! -d "$APP_BUNDLE/Contents" ]; then
            echo "$APP_BUNDLE 不是合法 .app(缺 Contents/)"
            return 1
        fi
        if [ ! -x "$exe" ]; then
            echo "主二进制缺失或不可执行:$exe"
            return 1
        fi
        if [ ! -f "$APP_BUNDLE/Contents/Info.plist" ]; then
            echo "Info.plist 缺失"
            return 1
        fi
        echo ".app 结构完整(二进制 $(basename "$exe") $(wc -c < "$exe" | tr -d ' ') 字节)"
        return 0
    }
    tcase "macOS .app 结构完整(Contents/ + 可执行二进制 + Info.plist)" check_app_layout

    check_info_plist() {
        local plist="$APP_BUNDLE/Contents/Info.plist"
        local missing=""
        for key in CFBundleIdentifier CFBundleName CFBundleExecutable CFBundleShortVersionString CFBundleVersion; do
            if ! grep -q "<key>$key</key>" "$plist"; then
                missing="$missing $key"
            fi
        done
        if [ -n "$missing" ]; then
            echo "Info.plist 缺少键:$missing"
            return 1
        fi
        echo "Info.plist 必备键齐备"
        return 0
    }
    tcase "Info.plist 必备键齐备" check_info_plist

    check_info_version() {
        local plist="$APP_BUNDLE/Contents/Info.plist"
        local pkg short
        pkg=$(workspace_pkg_version)
        if [ -z "$pkg" ]; then
            echo "读不到 Cargo.toml [workspace.package].version"
            return 1
        fi
        short=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$plist" 2>/dev/null \
            || sed -n 's:.*<key>CFBundleShortVersionString</key>.*<string>\(.*\)</string>.*:\1:p' "$plist" | head -1)
        if [ "$short" != "$pkg" ]; then
            echo "Info.plist CFBundleShortVersionString=$short ≠ Cargo.toml=$pkg"
            return 1
        fi
        echo "Info.plist 版本与 Cargo.toml 一致($pkg)"
        return 0
    }
    tcase "Info.plist 版本与 Cargo.toml 一致" check_info_version

    check_no_dev_leftovers() {
        local junk
        junk=$(find "$APP_BUNDLE" \( -name '.DS_Store' -o -name '*.map' -o -name 'node_modules' \) 2>/dev/null | head -5)
        if [ -n "$junk" ]; then
            echo "bundle 内含开发残留:$(echo "$junk" | tr '\n' ' ')"
            return 1
        fi
        echo "bundle 内无开发残留"
        return 0
    }
    tcase "bundle 内无开发残留(.DS_Store / sourcemap / node_modules)" check_no_dev_leftovers

    check_installer_upgrade() {
        ZHUYE_INSTALL_BIN="$RELEASE_DIR/zhuye-desktop" \
            ZHUYE_INSTALL_APP="$APP_BUNDLE" installer_upgrade_ok \
            "$ROOT" "$RELEASE_DIR/zhuye-desktop" "$APP_BUNDLE"
    }
    tcase "安装脚本覆盖升级替换二进制与 .app" check_installer_upgrade

    check_installed_binary_launch() {
        local tmp home prefix
        tmp=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-installed-launch.XXXXXX") || return 1
        home="$tmp/home"
        prefix="$tmp/bin"
        mkdir -p "$home"
        if ! HOME="$home" ZHUYE_INSTALL_BIN="$RELEASE_DIR/zhuye-desktop" \
            ZHUYE_INSTALL_APP="$APP_BUNDLE" bash "$ROOT/scripts/install.sh" \
            --prefix="$prefix" --app-dir="$tmp/Applications" >/dev/null; then
            rm -rf "$tmp"
            return 1
        fi
        local log="$RESULT_DIR/installed-binary-launch.log"
        local rc=0
        HOME="$home" ZHUYE_HEADLESS=1 run_with_timeout 10 \
            "$prefix/zhuye-desktop" --help >"$log" 2>&1 || rc=$?
        if [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ]; then
            echo "已安装二进制启动失败(退出码 $rc):"
            tail -8 "$log" 2>/dev/null | sed 's/^/         │ /'
            return 1
        fi
        [ -x "$prefix/zhuye-desktop" ] || {
            echo "安装升级后二进制缺失:$prefix/zhuye-desktop"
            return 1
        }
        rm "$prefix/zhuye-desktop"
        [ -e "$prefix/zhuye-desktop" ] && {
            echo "卸载后二进制仍存在:$prefix/zhuye-desktop"
            return 1
        }
        rm -rf "$tmp"
        if [ "$rc" -eq 0 ] || [ "$rc" -eq 124 ]; then
            echo "已安装二进制启动、升级与卸载冒烟通过(启动退出码 $rc)"
            return 0
        fi
        return 1
    }
    tcase "已安装二进制启动 / 升级 / 卸载冒烟(隔离 HOME)" check_installed_binary_launch

    # 必须用 --verify --deep --strict 验**封印有效性**,不能只看 `codesign -dv`
    # 是否成功 —— -dv 是显示动词,主二进制上有链接器顺手落的 ad-hoc 内嵌签名
    # 就能过,而 bundle 封印(_CodeSignature/CodeResources)可能完全缺失;
    # 那种包下载后 Gatekeeper 直接判「已损坏」(v0.0.1 DMG 实测)。
    # 缺 codesign 时记 SKIP 而不是 PASS —— 「没验」不能伪装成「验过」。
    if require_cmd codesign; then
        check_codesign() {
            if ! codesign --verify --deep --strict "$APP_BUNDLE" 2> "$RESULT_DIR/codesign-verify.log"; then
                echo "codesign 封印校验失败(--verify --deep --strict):"
                tail -3 "$RESULT_DIR/codesign-verify.log" 2>/dev/null | sed 's/^/         │ /'
                return 1
            fi
            # 授权必须已嵌入签名(scripts/build.sh 通过 --entitlements 传入
            # assets/macos/Entitlements.plist)。封印校验只验完整性,授权
            # 缺失验不出 —— 而 entitlements 决定分发渠道能力(公证/App Store)。
            if ! codesign_entitlements_ok "$APP_BUNDLE" "$RESULT_DIR/codesign-entitlements.log"; then
                echo "签名未嵌入授权(--entitlements 读不到)—— Entitlements.plist 接线缺失:"
                echo "         │ 期望 scripts/build.sh 使用 assets/macos/Entitlements.plist"
                return 1
            fi
            echo "codesign 封印校验通过 + 授权已嵌入($(codesign -dv "$APP_BUNDLE" 2>&1 | grep -o 'Signature=.*' | head -1))"
            return 0
        }
        tcase "macOS 签名成立(bundle 封印可校验 + 授权已嵌入)" check_codesign
    else
        tskip "macOS 签名成立(bundle 封印可校验 + 授权已嵌入)" "本机无 codesign"
    fi

    # DMG 是 macOS 真正发出去的形态 —— 散装 .app 封印了不代表 DMG 里的
    # 那份也封印了(签名发生在打包期才有效,后置封印救不了已打好的 DMG)。
    # 必须挂载 DMG 直接验里面那份 .app 的封印。
    DMG_FILE=$(find "$DIST_DIR/dmg" -maxdepth 1 -type f -name '*.dmg' 2>/dev/null | head -1)
    if [ -n "$DMG_FILE" ]; then
        if require_cmd hdiutil; then
            check_dmg_signature() {
                local mount
                mount=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-dmg-audit.XXXXXX")
                if ! run_with_timeout 120 hdiutil attach -readonly -nobrowse -noautoopen \
                    -mountpoint "$mount" "$DMG_FILE" >/dev/null 2>&1; then
                    echo "DMG 挂载失败/超时:$DMG_FILE"
                    rm -rf "$mount"
                    return 1
                fi
                local rc=1
                local inner
                inner=$(find "$mount" -maxdepth 1 -name '*.app' 2>/dev/null | head -1)
                if [ -z "$inner" ]; then
                    echo "DMG 顶层找不到 .app"
                elif ! codesign --verify --deep --strict "$inner" 2> "$RESULT_DIR/codesign-dmg-verify.log"; then
                    echo "DMG 内 .app 封印校验失败(--verify --deep --strict):"
                    tail -3 "$RESULT_DIR/codesign-dmg-verify.log" 2>/dev/null | sed 's/^/         │ /'
                else
                    echo "DMG 内 .app 封印校验通过($(basename "$DMG_FILE"))"
                    rc=0
                fi
                hdiutil detach "$mount" -force >/dev/null 2>&1 || true
                rm -rf "$mount"
                return "$rc"
            }
            tcase "macOS DMG 内 .app 封印可校验(真正发出的形态)" check_dmg_signature
        else
            tskip "macOS DMG 内 .app 封印可校验(真正发出的形态)" "本机无 hdiutil"
        fi
    fi
fi

# ── 3. Linux:.deb / .AppImage 内容 ────────────────────────────────────────
if [ -n "$DEB_FILE" ]; then
    if require_cmd dpkg-deb; then
        check_deb_contents() {
            local pkg_version
            pkg_version=$(workspace_pkg_version)
            if [ -z "$pkg_version" ]; then
                echo "读不到 Cargo.toml 版本"; return 1
            fi
            # control 元数据:版本必须与 Cargo.toml 一致。
            local deb_version
            deb_version=$(dpkg-deb -f "$DEB_FILE" Version 2>/dev/null)
            if [ "$deb_version" != "$pkg_version" ]; then
                echo ".deb control Version=$deb_version ≠ Cargo.toml=$pkg_version"
                return 1
            fi
            # 解包验真实布局:可执行文件 / .desktop / 图标。
            local root
            root=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-deb-audit.XXXXXX")
            dpkg-deb -x "$DEB_FILE" "$root" 2>/dev/null || { echo "dpkg-deb -x 解包失败"; return 1; }
            local exe="$root/usr/bin/zhuye-desktop"
            if [ ! -x "$exe" ]; then
                echo ".deb 缺少可执行文件 usr/bin/zhuye-desktop(实际:$(ls "$root/usr/bin" 2>/dev/null))"
                return 1
            fi
            local desktop
            desktop=$(find "$root/usr/share/applications" -name '*.desktop' 2>/dev/null | head -1)
            if [ -z "$desktop" ]; then
                echo ".deb 缺少 .desktop 文件"
                return 1
            fi
            grep -q '^Exec=' "$desktop" || { echo ".desktop 缺 Exec 键"; return 1; }
            if ! find "$root/usr/share/icons" -type f 2>/dev/null | grep -q .; then
                echo ".deb 缺少图标(/usr/share/icons)"
                return 1
            fi
            rm -rf "$root"
            echo ".deb 深度校验通过(可执行 + .desktop(Exec) + 图标 + control 版本 $pkg_version)"
            return 0
        }
        tcase ".deb 深度校验(可执行 / .desktop / 图标 / control 版本)" check_deb_contents
    else
        tskip ".deb 深度校验(可执行 / .desktop / 图标 / control 版本)" "本机无 dpkg-deb"
    fi
fi

if [ -n "$APPIMAGE_FILE" ]; then
    if require_cmd file; then
        check_appimage() {
            local root
            root=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-appimage-audit.XXXXXX")
            cp "$APPIMAGE_FILE" "$root/app.AppImage"
            # APPIMAGE_EXTRACT_AND_RUN=1:强制走内嵌的 squashfs 离线解包,
            # 不试 FUSE —— CI 无 /dev/fuse,默认路径会阻塞或提示挂载失败。
            # 看门狗 180s:解包卡住不能让审查步骤无限等(与 check_msi 同理)。
            local rc=0
            (
                cd "$root"
                chmod +x app.AppImage
                APPIMAGE_EXTRACT_AND_RUN=1 run_with_timeout 180 ./app.AppImage --appimage-extract
            ) >"$root/extract.log" 2>&1 || rc=$?
            if [ "$rc" -ne 0 ]; then
                echo "--appimage-extract 解包失败/超时(rc=$rc)"
                tail -5 "$root/extract.log" 2>/dev/null | sed 's/^/         │ /'
                rm -rf "$root"
                return 1
            fi
            [ -e "$root/squashfs-root/AppRun" ] || { echo "AppImage 缺 AppRun"; rm -rf "$root"; return 1; }
            local desktop
            desktop=$(find "$root/squashfs-root" -maxdepth 1 -name '*.desktop' | head -1)
            [ -n "$desktop" ] || { echo "AppImage 缺 .desktop"; rm -rf "$root"; return 1; }
            grep -q '^Exec=' "$desktop" || { echo "AppImage .desktop 缺 Exec 键"; rm -rf "$root"; return 1; }
            rm -rf "$root"
            echo ".AppImage 解包校验通过(AppRun + .desktop(Exec))"
            return 0
        }
        tcase ".AppImage 深度校验(AppRun / .desktop)" check_appimage
    else
        tskip ".AppImage 深度校验(AppRun / .desktop)" "本机无 file 命令"
    fi
fi

# ── 4. Windows:.exe / .msi ──────────────────────────────────────────────
if [ -n "$EXE_FILE" ]; then
    check_windows_exe() {
        [ -s "$EXE_FILE" ] && [ -x "$EXE_FILE" ] || { echo ".exe 缺失或不可执行:$EXE_FILE"; return 1; }
        local pkg_version out
        pkg_version=$(workspace_pkg_version)
        out=$("$EXE_FILE" --version 2>/dev/null | tr -d '\r' || true)
        if [ -n "$pkg_version" ] && [ -n "$out" ] && [[ "$out" != *"$pkg_version"* ]]; then
            echo "zhuye-desktop.exe --version='$out' ≠ Cargo.toml=$pkg_version"
            return 1
        fi
        echo "Windows .exe 校验通过($(basename "$EXE_FILE"), $(wc -c < "$EXE_FILE" | tr -d ' ') 字节)"
    }
    tcase "Windows .exe 可执行与版本校验" check_windows_exe
fi

if [ -n "$MSI_FILE" ]; then
    if require_cmd msiexec powershell; then
    check_msi() {
        local pkg_version
        pkg_version=$(workspace_pkg_version)
        if [ -z "$pkg_version" ]; then
            echo "读不到 Cargo.toml 版本"; return 1
        fi
        # 管理解包路径 A:msiexec /a(服务参与,CI 上偶发挂死 —— 必须
        # 加看门狗,否则审查步骤无限等,烧光整个 job)。
        local dir
        dir=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-msi-audit.XXXXXX")
        # cygpath:git-bash 的 mktemp 路径要转成 Windows 路径给 msiexec。
        local windir="$dir"
        command -v cygpath >/dev/null 2>&1 && windir=$(cygpath -w "$dir")
        local msi_win
        msi_win=$(cygpath -w "$MSI_FILE" 2>/dev/null || echo "$MSI_FILE")
        echo "msiexec 管理映像解包(看门狗 180s)..."
        if run_with_timeout 180 msiexec /a "$msi_win" /qn TARGETDIR="$windir"; then
            local exe
            exe=$(find "$dir" -name 'zhuye-desktop*.exe' -o -name 'ZhuYe*.exe' 2>/dev/null | head -1)
            [ -n "$exe" ] || { echo ".msi 解包后未找到主 exe"; rm -rf "$dir"; return 1; }
            local ver
            ver=$(powershell -NoProfile -Command "(Get-Item '$(cygpath -w "$exe" 2>/dev/null || echo "$exe")').VersionInfo.ProductVersion" 2>/dev/null | tr -d '\r')
            rm -rf "$dir"
            if [ -n "$ver" ] && [ "$ver" != "$pkg_version" ]; then
                echo "exe ProductVersion=$ver ≠ Cargo.toml=$pkg_version"
                return 1
            fi
            echo ".msi 深度校验通过(msiexec 解包,exe 版本 $pkg_version)"
            return 0
        fi
        echo "msiexec 路径失败/超时 —— 改走 COM 只读表查询(不经 Windows Installer 服务)"
        rm -rf "$dir"
        # 管理解包路径 B:WindowsInstaller.Installer COM 打开数据库只读,
        # 直接查 Property / File 表 —— 不执行安装序列,不碰服务,不会挂。
        # exe 存在性经 File 表(负载文件清单)确认;FileName 可能是
        # "短名|长名" 语法,匹配按包含 + .exe 结尾而非行首锚定。
        local ps_script psout
        ps_script=$(cat <<'PSEOF'
$ErrorActionPreference = 'Stop'
$i = New-Object -ComObject WindowsInstaller.Installer
$db = $i.GetType().InvokeMember('OpenDatabase','InvokeMethod',$null,$i,@($env:MSI_WIN,0))
$q = "SELECT Value FROM Property WHERE Property = 'ProductVersion'"
$v = $db.GetType().InvokeMember('OpenView','InvokeMethod',$null,$db,@($q))
$v.GetType().InvokeMember('Execute','InvokeMethod',$null,$v,$null)
$r = $v.GetType().InvokeMember('Fetch','InvokeMethod',$null,$v,$null)
Write-Output ("VERSION=" + $r.GetType().InvokeMember('StringData','GetProperty',$null,$r,@(1)))
$q2 = "SELECT FileName FROM File"
$v2 = $db.GetType().InvokeMember('OpenView','InvokeMethod',$null,$db,@($q2))
$v2.GetType().InvokeMember('Execute','InvokeMethod',$null,$v2,$null)
$found = 0
while ($true) {
    $row = $v2.GetType().InvokeMember('Fetch','InvokeMethod',$null,$v2,$null)
    if ($null -eq $row) { break }
    $n = $row.GetType().InvokeMember('StringData','GetProperty',$null,$row,@(1))
    if ($n -match '(zhuye|ZhuYe).*\.exe$') { $found = 1; Write-Output ("EXE=" + $n) }
}
Write-Output ("EXE_FOUND=" + $found)
PSEOF
)
        psout=$(MSI_WIN="$msi_win" powershell -NoProfile -ExecutionPolicy Bypass -Command "$ps_script" 2>&1 | tr -d '\r')
        echo "$psout" | sed 's/^/         │ /'
        local ver exe_found
        ver=$(echo "$psout" | sed -n 's/^VERSION=//p' | head -1)
        exe_found=$(echo "$psout" | sed -n 's/^EXE_FOUND=//p' | head -1)
        if [ "$exe_found" != "1" ]; then
            echo ".msi File 表中未找到主 exe(COM 只读路径)"
            return 1
        fi
        if [ -n "$ver" ] && [ "$ver" != "$pkg_version" ]; then
            echo "ProductVersion=$ver ≠ Cargo.toml=$pkg_version"
            return 1
        fi
        echo ".msi 深度校验通过(COM 只读表查询,exe 存在,版本 $pkg_version)"
        return 0
    }
    tcase ".msi 深度校验(管理映像解包 + exe 版本)" check_msi
    else
        tskip ".msi 深度校验(管理映像解包 + exe 版本)" "缺 msiexec 或 powershell"
    fi
fi

# ── 5. 启动冒烟:二进制真的能起来(退出码 124 = 被超时杀 = 正常运行) ──────
# 默认关:本机跑门禁会弹真窗口抢焦点。CI(CI=1)或显式
# ARTIFACT_LAUNCH_SMOKE=1 时启用;Linux 需 xvfb-run(无则该条跳过)。
launch_smoke_enabled() {
    [ "${ARTIFACT_LAUNCH_SMOKE:-0}" = "1" ] || [ "${CI:-0}" = "true" ] || [ "${CI:-0}" = "1" ]
}

if launch_smoke_enabled; then
    if [ -n "$APP_BUNDLE" ]; then
        check_launch_smoke_macos() {
            local exe
            exe=$(app_executable "$APP_BUNDLE" || true)
            [ -n "$exe" ] && [ -x "$exe" ] || { echo "读不到可执行文件"; return 1; }
            run_with_timeout 8 "$exe"
            local rc=$?
            # 124 = 超时杀掉(= 一直活着);0 = 自行退出也算起动成功。
            if [ "$rc" -eq 124 ] || [ "$rc" -eq 0 ]; then
                echo "macOS 二进制启动冒烟通过(退出码 $rc)"
                return 0
            fi
            echo "macOS 二进制启动即崩(退出码 $rc)"
            return 1
        }
        tcase "macOS 启动冒烟(二进制 8s 内不崩)" check_launch_smoke_macos
    fi

    if [ -n "$DEB_FILE" ] || [ -n "$APPIMAGE_FILE" ]; then
        if require_cmd xvfb-run; then
            check_launch_smoke_linux() {
                local target=""
                if [ -n "$DEB_FILE" ]; then
                    local root
                    root=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-launch-deb.XXXXXX")
                    dpkg-deb -x "$DEB_FILE" "$root" 2>/dev/null
                    target="$root/usr/bin/zhuye-desktop"
                elif [ -n "$APPIMAGE_FILE" ]; then
                    target="$APPIMAGE_FILE"
                    chmod +x "$target" 2>/dev/null
                fi
                [ -n "$target" ] && [ -e "$target" ] || { echo "找不到可启动的二进制"; return 1; }
                run_with_timeout 10 xvfb-run -a "$target"
                local rc=$?
                if [ "$rc" -eq 124 ] || [ "$rc" -eq 0 ]; then
                    echo "Linux 二进制启动冒烟通过(退出码 $rc)"
                    return 0
                fi
                echo "Linux 二进制启动即崩(退出码 $rc)"
                return 1
            }
            tcase "Linux 启动冒烟(xvfb 下 10s 内不崩)" check_launch_smoke_linux
        else
            tskip "Linux 启动冒烟(xvfb 下 10s 内不崩)" "本机无 xvfb-run(仅 CI ubuntu 可跑)"
        fi
    fi
fi

# ── 6. 门禁自测(与自测脚本共享生产断言,rust-testing:测试也要测)────
tcase "门禁自测(codesign 授权断言)" bash "$HERE/codesign-entitlements.test.sh"

tfinish
