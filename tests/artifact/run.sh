#!/usr/bin/env bash
# tests/artifact/run.sh —— 发布产物审查层(发布门禁 L4)。
#
# 这一层不看源码,看**真正要发出去的东西**:
#   - bundle 是否存在(按平台找 .app / .deb / .AppImage / -setup.exe / .msi);
#   - macOS .app 的 Info.plist 键是否齐、版本是否与 Cargo.toml 一致;
#   - 原生 GPUI 资源(.icns / 可执行文件)是否完备;
#   - bundle 里有没有开发残留(.DS_Store / sourcemap / node_modules);
#   - macOS 签名封印是否可校验(散装 .app + 挂载 DMG 验里面那份 .app ——
#     后者才是真正发出去的形态);
#   - Linux .deb 深度解包(usr/bin 可执行 / .desktop(Exec) / 图标 /
#     control 版本)与 .AppImage 解包(AppRun / .desktop);
#   - Windows -setup.exe 安装向导校验（PE COFF 机器码 + Inno Setup + 可执行架构静默安装冒烟）与 .msi 深度校验（Template 架构 + 管理映像/COM 表 + exe 版本）;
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
export CEF_SMOKE_LABEL=optimized
: > "$RESULT_DIR/cef-smoke-timing.log"
: > "$RESULT_DIR/package-timing.log"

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
            MINGW*:setup|MSYS*:setup|CYGWIN*:setup) dir=setup; pattern='*-setup.exe'; kind=f ;;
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
SETUP_FILE=""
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
        SETUP_FILE=$(find "$DIST_DIR/setup" -maxdepth 1 -type f -name '*-setup.exe' 2>/dev/null | head -1)
        EXE_FILE=$(find "$DIST_DIR/exe" -maxdepth 1 -type f -name '*.exe' 2>/dev/null | head -1)
        ;;
esac

FOUND_ANY=""
[ -n "$APP_BUNDLE" ] && FOUND_ANY=1
[ -n "$DEB_FILE" ] && FOUND_ANY=1
[ -n "$APPIMAGE_FILE" ] && FOUND_ANY=1
[ -n "$MSI_FILE" ] && FOUND_ANY=1
[ -n "$SETUP_FILE" ] && FOUND_ANY=1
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

# 直接运行安装包内的 Sidecar，确保 CEF 真实启动而非回退本机浏览器。
check_cef_smoke() {
    local sidecar="$1" cef_dir="$2"
    export CEF_SMOKE_REPORT="$RESULT_DIR/cef-smoke-timing.log"
    export PYTHONUTF8=1
    if [ "$PLATFORM" = Linux ] && [ -z "${DISPLAY:-}" ]; then
        require_cmd xvfb-run || { echo "CEF 渲染测试需要 xvfb-run"; return 1; }
        LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a python3 "$HERE/cef_smoke.py" "$sidecar" "$cef_dir"
    elif [ "$PLATFORM" = Darwin ] && command -v sandbox-exec >/dev/null 2>&1; then
        sandbox-exec -p '(version 1) (allow default) (deny network-outbound) (allow network-outbound (remote ip "localhost:*"))' \
            python3 "$HERE/cef_smoke.py" "$sidecar" "$cef_dir"
    else
        python3 "$HERE/cef_smoke.py" "$sidecar" "$cef_dir"
    fi
}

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

    check_macos_cef_bundle() {
        local host_app="$APP_BUNDLE/Contents/Frameworks/ZhuyeBrowserHost.app"
        local sidecar="$host_app/Contents/MacOS/zhuye-browser-host"
        local fw_dir="$host_app/Contents/Frameworks"
        local meta="$host_app/Contents/Resources/runtime-meta.json"

        [ -x "$sidecar" ] || {
            echo "缺少内置 CEF Sidecar: $sidecar"
            return 1
        }
        [ -s "$fw_dir/Chromium Embedded Framework.framework/Chromium Embedded Framework" ] || {
            echo "缺少 Chromium Embedded Framework.framework: $fw_dir"
            return 1
        }
        for helper in \
            "ZhuyeBrowserHost Helper.app/Contents/MacOS/ZhuyeBrowserHost Helper" \
            "ZhuyeBrowserHost Helper (GPU).app/Contents/MacOS/ZhuyeBrowserHost Helper (GPU)" \
            "ZhuyeBrowserHost Helper (Plugin).app/Contents/MacOS/ZhuyeBrowserHost Helper (Plugin)" \
            "ZhuyeBrowserHost Helper (Renderer).app/Contents/MacOS/ZhuyeBrowserHost Helper (Renderer)" \
            "ZhuyeBrowserHost Helper (Alerts).app/Contents/MacOS/ZhuyeBrowserHost Helper (Alerts)"; do
            [ -x "$fw_dir/$helper" ] || {
                echo "缺少 CEF Helper 进程 bundle: $fw_dir/$helper"
                return 1
            }
        done
        [ -f "$meta" ] || {
            echo "缺少内置 CEF 元数据: $meta"
            return 1
        }
        if ! grep -Eq '"cefOsr"[[:space:]]*:[[:space:]]*true' "$meta"; then
            echo "runtime-meta.json 未声明 cefOsr=true: $meta"
            return 1
        fi
        if ! grep -Eq '"source"[[:space:]]*:[[:space:]]*"built-in"' "$meta"; then
            echo "runtime-meta.json 未声明 source=built-in: $meta"
            return 1
        fi
        if command -v codesign >/dev/null 2>&1; then
            if ! codesign --verify --deep --strict "$host_app" 2>"$RESULT_DIR/codesign-cef-verify.log"; then
                echo "ZhuyeBrowserHost.app 封印校验失败:"
                tail -3 "$RESULT_DIR/codesign-cef-verify.log" 2>/dev/null | sed 's/^/         │ /'
                return 1
            fi
        fi
        # 自检看门狗按执行形态分级：侧车 Mach-O 含宿主架构（原生执行）维持
        # 30s；不含（arm64 CI 宿主跑 x86_64 产物 = Rosetta 2 翻译执行）时放宽
        # 到 300s —— 首次 dlopen 约 200MB 的 libcef 需要逐页 AOT 翻译，首跑
        # 可达数十秒且中途零输出，30s 看门狗会误杀（v0.1.0 release CI
        # macos-x86_64 job 实测：arm64 原生自检 1.5s，x86_64 翻译执行 30s
        # 超时被杀且日志为空）。
        local sc_timeout=30
        local host_arch sidecar_arches
        host_arch=$(uname -m)
        sidecar_arches=$(lipo -info "$sidecar" 2>/dev/null | sed -n 's/.*is architecture: //p; s/.*are: //p')
        case " $sidecar_arches " in
            *" $host_arch "*) ;;
            *) sc_timeout=300 ;;
        esac
        if ! run_with_timeout "$sc_timeout" "$sidecar" --self-check >"$RESULT_DIR/cef-self-check.log" 2>&1; then
            echo "内置 zhuye-browser-host --self-check 失败(看门狗 ${sc_timeout}s):"
            tail -6 "$RESULT_DIR/cef-self-check.log" 2>/dev/null | sed 's/^/         │ /'
            return 1
        fi
        echo "macOS 内置 CEF OSR Bundle 校验通过(5 Helpers + Framework + --self-check)"
        return 0
    }
    tcase "macOS 内置 CEF OSR Bundle 完整与自检通过" check_macos_cef_bundle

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
            rm -rf "$tmp"
            return 1
        fi
        [ -x "$prefix/zhuye-desktop" ] || {
            echo "安装升级后二进制缺失:$prefix/zhuye-desktop"
            rm -rf "$tmp"
            return 1
        }
        rm "$prefix/zhuye-desktop"
        [ -e "$prefix/zhuye-desktop" ] && {
            echo "卸载后二进制仍存在:$prefix/zhuye-desktop"
            rm -rf "$tmp"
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
                local mount started=$SECONDS
                mount=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-dmg-audit.XXXXXX")
                if ! run_with_timeout 120 hdiutil attach -readonly -nobrowse -noautoopen \
                    -mountpoint "$mount" "$DMG_FILE" >/dev/null 2>&1; then
                    echo "DMG 挂载失败/超时:$DMG_FILE"
                    rm -rf "$mount"
                    return 1
                fi
                echo "DMG ${CEF_SMOKE_LABEL:-optimized} 挂载耗时 $((SECONDS - started)) 秒" >> "$RESULT_DIR/package-timing.log"
                local rc=1
                local inner
                inner=$(find "$mount" -maxdepth 1 -name '*.app' 2>/dev/null | head -1)
                if [ -z "$inner" ]; then
                    echo "DMG 顶层找不到 .app"
                elif [ ! -s "$inner/Contents/Frameworks/ZhuyeBrowserHost.app/Contents/Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework" ]; then
                    echo "DMG 内 .app 缺少内置 ZhuyeBrowserHost.app CEF Framework"
                elif ! codesign --verify --deep --strict "$inner" 2> "$RESULT_DIR/codesign-dmg-verify.log"; then
                    echo "DMG 内 .app 封印校验失败(--verify --deep --strict):"
                    tail -3 "$RESULT_DIR/codesign-dmg-verify.log" 2>/dev/null | sed 's/^/         │ /'
                elif ! check_cef_smoke "$inner/Contents/Frameworks/ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host" "$inner/Contents/Frameworks/ZhuyeBrowserHost.app/Contents/Frameworks"; then
                    echo "DMG 内 CEF 离线页面验证失败"
                else
                    echo "DMG 内 .app 封印和 CEF 离线页面验证通过($(basename "$DMG_FILE"))"
                    rc=0
                fi
                hdiutil detach "$mount" -force >/dev/null 2>&1 || true
                rm -rf "$mount"
                return "$rc"
            }
            tcase "macOS DMG 内 .app 封印可校验(真正发出的形态)" check_dmg_signature
            baseline_dmg="$DIST_DIR/.baseline/dmg/$(basename "$DMG_FILE")"
            if [ -f "$baseline_dmg" ]; then
                check_baseline_dmg() { local DMG_FILE="$baseline_dmg" CEF_SMOKE_LABEL=baseline; export CEF_SMOKE_LABEL; check_dmg_signature; }
                tcase "基线 DMG 安装包与 CEF 对照" check_baseline_dmg
            fi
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
            local started=$SECONDS
            dpkg-deb -x "$DEB_FILE" "$root" 2>/dev/null || { echo "dpkg-deb -x 解包失败"; return 1; }
            echo "DEB ${CEF_SMOKE_LABEL:-optimized} 解包耗时 $((SECONDS - started)) 秒" >> "$RESULT_DIR/package-timing.log"
            local exe="$root/usr/bin/zhuye-desktop"
            if [ ! -x "$exe" ]; then
                echo ".deb 缺少可执行文件 usr/bin/zhuye-desktop(实际:$(ls "$root/usr/bin" 2>/dev/null))"
                return 1
            fi
            if [ ! -x "$root/usr/bin/zhuye-browser-host" ] \
                || [ ! -s "$root/usr/bin/cef/libcef.so" ] \
                || [ ! -s "$root/usr/bin/cef/icudtl.dat" ] \
                || [ ! -f "$root/usr/bin/cef/runtime-meta.json" ]; then
                echo ".deb 缺少内置 CEF 运行时载荷(zhuye-browser-host / cef/libcef.so / icudtl.dat / runtime-meta.json)"
                return 1
            fi
            if ! check_cef_smoke "$root/usr/bin/zhuye-browser-host" "$root/usr/bin/cef"; then
                rm -rf "$root"; return 1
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
        baseline_deb="$DIST_DIR/.baseline/deb/$(basename "$DEB_FILE")"
        if [ -f "$baseline_deb" ]; then
            check_baseline_deb() { local DEB_FILE="$baseline_deb" CEF_SMOKE_LABEL=baseline; export CEF_SMOKE_LABEL; check_deb_contents; }
            tcase "基线 DEB 安装包与 CEF 对照" check_baseline_deb
        fi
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
            local rc=0 started=$SECONDS
            (
                cd "$root"
                chmod +x app.AppImage
                if [ -n "${APPIMAGE_EXTRACT_RUNNER:-}" ]; then
                    APPIMAGE_EXTRACT_AND_RUN=1 run_with_timeout 180 "$APPIMAGE_EXTRACT_RUNNER" ./app.AppImage --appimage-extract
                else
                    APPIMAGE_EXTRACT_AND_RUN=1 run_with_timeout 180 ./app.AppImage --appimage-extract
                fi
            ) >"$root/extract.log" 2>&1 || rc=$?
            if [ "$rc" -ne 0 ] \
                && [ -z "${APPIMAGE_EXTRACT_RUNNER:-}" ] \
                && is_rosetta_linux \
                && appimage_extract_hit_enoexec "$rc" "$root/extract.log"; then
                # Kiri / Rosetta 2 的 x86_64 ELF 加载器会以 ENOEXEC 拒绝 e_ident[8..11]=AI\x02；
                # 仅在确认原包头含合法 ELF + Type-2 AI\x02 魔数后，对临时审计副本清零这 3 字节再运行真实自解压。
                if appimage_strip_type2_magic_for_rosetta "$root/app.AppImage" >>"$root/extract.log" 2>&1; then
                    rm -rf "$root/squashfs-root"
                    rc=0
                    (
                        cd "$root"
                        APPIMAGE_EXTRACT_AND_RUN=1 run_with_timeout 180 ./app.AppImage --appimage-extract
                    ) >"$root/extract.log" 2>&1 || rc=$?
                fi
            fi
            if [ "$rc" -ne 0 ]; then
                echo "--appimage-extract 解包失败/超时(rc=$rc)"
                tail -5 "$root/extract.log" 2>/dev/null | sed 's/^/         │ /'
                rm -rf "$root"
                return 1
            fi
            echo "AppImage ${CEF_SMOKE_LABEL:-optimized} 解包耗时 $((SECONDS - started)) 秒" >> "$RESULT_DIR/package-timing.log"
            [ -e "$root/squashfs-root/AppRun" ] || { echo "AppImage 缺 AppRun"; rm -rf "$root"; return 1; }
            if [ ! -x "$root/squashfs-root/usr/bin/zhuye-browser-host" ] \
                || [ ! -s "$root/squashfs-root/usr/bin/cef/libcef.so" ] \
                || [ ! -s "$root/squashfs-root/usr/bin/cef/icudtl.dat" ] \
                || [ ! -f "$root/squashfs-root/usr/bin/cef/runtime-meta.json" ]; then
                echo "AppImage 缺少内置 CEF 运行时载荷(usr/bin/zhuye-browser-host / cef/libcef.so)"
                rm -rf "$root"
                return 1
            fi
            if ! check_cef_smoke "$root/squashfs-root/usr/bin/zhuye-browser-host" "$root/squashfs-root/usr/bin/cef"; then
                rm -rf "$root"; return 1
            fi
            local desktop
            desktop=$(find "$root/squashfs-root" -maxdepth 1 -name '*.desktop' | head -1)
            [ -n "$desktop" ] || { echo "AppImage 缺 .desktop"; rm -rf "$root"; return 1; }
            grep -q '^Exec=' "$desktop" || { echo "AppImage .desktop 缺 Exec 键"; rm -rf "$root"; return 1; }
            rm -rf "$root"
            echo ".AppImage 解包校验通过(AppRun + .desktop(Exec))"
            return 0
        }
        tcase ".AppImage 深度校验(AppRun / .desktop)" check_appimage
        baseline_appimage="$DIST_DIR/.baseline/appimage/$(basename "$APPIMAGE_FILE")"
        if [ -f "$baseline_appimage" ]; then
            check_baseline_appimage() { local APPIMAGE_FILE="$baseline_appimage" CEF_SMOKE_LABEL=baseline; export CEF_SMOKE_LABEL; check_appimage; }
            tcase "基线 AppImage 安装包与 CEF 对照" check_baseline_appimage
        fi
    else
        tskip ".AppImage 深度校验(AppRun / .desktop)" "本机无 file 命令"
    fi
fi

# ── 4. Windows:-setup.exe / .exe / .msi ──────────────────────────────────
verify_windows_bin_pe() {
    local bin="$1" expected_arch="$2" expected_ver="${3:-}"
    [ -s "$bin" ] || { echo "Windows 二进制缺失或为空:$bin"; return 1; }
    local actual_mach expected_mach
    actual_mach=$(pe_machine_hex "$bin" || true)
    [ -n "$actual_mach" ] || { echo "无效 PE/COFF 可执行头:$bin"; return 1; }
    if [ -n "$expected_arch" ]; then
        expected_mach=$(win_arch_to_pe_machine "$expected_arch" || true)
        if [ -n "$expected_mach" ] && [ "$actual_mach" != "$expected_mach" ]; then
            echo "PE Machine=$actual_mach (${bin}) ≠ 预期 ${expected_arch} ($expected_mach)"
            return 1
        fi
    fi
    if [ -n "$expected_ver" ] && command -v powershell >/dev/null 2>&1; then
        local win_bin vi_ver
        win_bin=$(cygpath -w "$bin" 2>/dev/null || echo "$bin")
        vi_ver=$(powershell -NoProfile -Command "(Get-Item '$win_bin').VersionInfo.ProductVersion" 2>/dev/null | pe_version_trim || true)
        if [ -n "$vi_ver" ] && [ "$vi_ver" != "$expected_ver" ]; then
            echo "PE VersionInfo.ProductVersion=$vi_ver ≠ Cargo.toml=$expected_ver ($bin)"
            return 1
        fi
    fi
    return 0
}

if [ -n "$SETUP_FILE" ]; then
    check_windows_setup() {
        [ -s "$SETUP_FILE" ] || { echo "setup 安装包缺失或为空:$SETUP_FILE"; return 1; }
        local pkg_version win_arch release_exe
        pkg_version=$(workspace_pkg_version)
        win_arch=$(win_arch_from_name "$SETUP_FILE")
        # 校验安装向导本身的 PE 头与 Inno Setup 标识
        verify_windows_bin_pe "$SETUP_FILE" "" "$pkg_version" || return 1
        if ! grep -a -q -F -- "Inno Setup" "$SETUP_FILE"; then
            echo "setup 安装包缺少 Inno Setup 特征标识:$SETUP_FILE"
            return 1
        fi
        # 校验打包源二进制的真实目标架构与版本资源
        release_exe="${RELEASE_DIR}/zhuye-desktop.exe"
        verify_windows_bin_pe "$release_exe" "$win_arch" "$pkg_version" || return 1

        if command -v powershell >/dev/null 2>&1 && windows_host_can_exec "$win_arch"; then
            local install_dir install_win uninst started=$SECONDS
            install_dir=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-setup-audit.XXXXXX")
            install_win=$(cygpath -w "$install_dir" 2>/dev/null || echo "$install_dir")
            if ! MSYS_NO_PATHCONV=1 run_with_timeout 120 "$SETUP_FILE" \
                /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER \
                /DIR="$install_win" /NOICONS; then
                rm -rf "$install_dir"
                echo "Inno Setup 静默安装冒烟失败:$SETUP_FILE"
                return 1
            fi
            echo "Setup ${CEF_SMOKE_LABEL:-optimized} 安装耗时 $((SECONDS - started)) 秒" >> "$RESULT_DIR/package-timing.log"
            local installed_exe="${install_dir}/zhuye-desktop.exe"
            if ! verify_windows_bin_pe "$installed_exe" "$win_arch" "$pkg_version"; then
                rm -rf "$install_dir"
                return 1
            fi
            local installed_askpass="${install_dir}/zhuye-ssh-askpass.exe"
            if ! verify_windows_bin_pe "$installed_askpass" "$win_arch" "$pkg_version"; then
                rm -rf "$install_dir"
                echo "setup 安装包缺失或受损: zhuye-ssh-askpass.exe"
                return 1
            fi
            local installed_sidecar="${install_dir}/zhuye-browser-host.exe"
            if ! verify_windows_bin_pe "$installed_sidecar" "$win_arch" ""; then
                rm -rf "$install_dir"
                echo "setup 安装包缺失或受损: zhuye-browser-host.exe"
                return 1
            fi
            if [ ! -s "${install_dir}/cef/libcef.dll" ] \
                || [ ! -s "${install_dir}/cef/icudtl.dat" ] \
                || [ ! -f "${install_dir}/cef/runtime-meta.json" ]; then
                rm -rf "$install_dir"
                echo "setup 安装包缺少内置 CEF 载荷(cef/libcef.dll / icudtl.dat / runtime-meta.json)"
                return 1
            fi
            local py_sidecar py_cef
            py_sidecar=$(cygpath -w "$installed_sidecar")
            py_cef=$(cygpath -w "$install_dir/cef")
            if ! check_cef_smoke "$py_sidecar" "$py_cef"; then
                uninst="${install_dir}/unins000.exe"
                [ ! -x "$uninst" ] || MSYS_NO_PATHCONV=1 run_with_timeout 60 "$uninst" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART >/dev/null 2>&1 || true
                rm -rf "$install_dir"; return 1
            fi
            local out
            if ! out=$("$installed_exe" --version 2>/dev/null | tr -d '\r') || [ -z "$out" ]; then
                rm -rf "$install_dir"
                echo "已安装 zhuye-desktop.exe --version 执行失败或输出为空"
                return 1
            fi
            if [ -n "$pkg_version" ] && [[ "$out" != *"$pkg_version"* ]]; then
                rm -rf "$install_dir"
                echo "已安装 zhuye-desktop.exe --version='$out' ≠ Cargo.toml=$pkg_version"
                return 1
            fi
            uninst="${install_dir}/unins000.exe"
            if [ ! -x "$uninst" ] || ! MSYS_NO_PATHCONV=1 run_with_timeout 60 "$uninst" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART >/dev/null 2>&1; then
                echo "setup 卸载失败"
                rm -rf "$install_dir"
                return 1
            fi
            rm -rf "$install_dir"
            echo "Windows setup 校验通过($(basename "$SETUP_FILE"), arch=${win_arch:-unknown}, 静默安装+卸载冒烟通过)"
        else
            echo "Windows setup 静态校验通过($(basename "$SETUP_FILE"), arch=${win_arch:-unknown}, 非当前可执行宿主已跳过运行态静默安装)"
        fi
        return 0
    }
    tcase "Windows setup 安装向导与载荷架构校验" check_windows_setup
    baseline_setup="$DIST_DIR/.baseline/setup/$(basename "$SETUP_FILE")"
    if [ -f "$baseline_setup" ]; then
        check_baseline_setup() { local SETUP_FILE="$baseline_setup" CEF_SMOKE_LABEL=baseline; export CEF_SMOKE_LABEL; check_windows_setup; }
        tcase "基线 setup 安装包与 CEF 对照" check_baseline_setup
    fi
fi

if [ -n "$EXE_FILE" ]; then
    check_windows_exe() {
        local pkg_version win_arch out
        pkg_version=$(workspace_pkg_version)
        win_arch=$(win_arch_from_name "$EXE_FILE")
        verify_windows_bin_pe "$EXE_FILE" "$win_arch" "$pkg_version" || return 1
        if command -v powershell >/dev/null 2>&1 && windows_host_can_exec "$win_arch"; then
            [ -x "$EXE_FILE" ] || { echo ".exe 不可执行:$EXE_FILE"; return 1; }
            if ! out=$("$EXE_FILE" --version 2>/dev/null | tr -d '\r') || [ -z "$out" ]; then
                echo "zhuye-desktop.exe --version 执行失败或输出为空"
                return 1
            fi
            if [ -n "$pkg_version" ] && [[ "$out" != *"$pkg_version"* ]]; then
                echo "zhuye-desktop.exe --version='$out' ≠ Cargo.toml=$pkg_version"
                return 1
            fi
            echo "Windows .exe 校验通过($(basename "$EXE_FILE"), arch=${win_arch:-unknown}, $(wc -c < "$EXE_FILE" | tr -d ' ') 字节)"
        else
            echo "Windows .exe PE 校验通过($(basename "$EXE_FILE"), arch=${win_arch:-unknown}, 交叉目标跳过运行)"
        fi
    }
    tcase "Windows .exe 架构与版本校验" check_windows_exe
fi

if [ -n "$MSI_FILE" ]; then
    if require_cmd msiexec powershell; then
    check_msi() {
        local pkg_version win_arch expected_tpl
        pkg_version=$(workspace_pkg_version)
        if [ -z "$pkg_version" ]; then
            echo "读不到 Cargo.toml 版本"; return 1
        fi
        win_arch=$(win_arch_from_name "$MSI_FILE")
        expected_tpl=""
        [ -n "$win_arch" ] && expected_tpl=$(win_arch_to_msi_template "$win_arch" || true)
        if [ -f "${RELEASE_DIR}/zhuye-desktop.exe" ]; then
            verify_windows_bin_pe "${RELEASE_DIR}/zhuye-desktop.exe" "$win_arch" "$pkg_version" || return 1
        fi

        local msi_win
        msi_win=$(cygpath -w "$MSI_FILE" 2>/dev/null || echo "$MSI_FILE")

        # 始终优先以 COM SummaryInformation 读取 Template（x64/Intel/Arm64）核验 MSI 目标平台
        local ps_script psout tpl_val ver exe_found
        ps_script=$(cat <<'PSEOF'
$ErrorActionPreference = 'Stop'
$i = New-Object -ComObject WindowsInstaller.Installer
$db = $i.GetType().InvokeMember('OpenDatabase','InvokeMethod',$null,$i,@($env:MSI_WIN,0))
$sum = $db.GetType().InvokeMember('SummaryInformation','GetProperty',$null,$db,@(0))
$tpl = $sum.GetType().InvokeMember('Property','GetProperty',$null,$sum,@(7))
Write-Output ("TEMPLATE=" + $tpl)
$q = "SELECT Value FROM Property WHERE Property = 'ProductVersion'"
$v = $db.GetType().InvokeMember('OpenView','InvokeMethod',$null,$db,@($q))
$v.GetType().InvokeMember('Execute','InvokeMethod',$null,$v,$null)
$r = $v.GetType().InvokeMember('Fetch','InvokeMethod',$null,$v,$null)
Write-Output ("VERSION=" + $r.GetType().InvokeMember('StringData','GetProperty',$null,$r,@(1)))
$q2 = "SELECT FileName FROM File"
$v2 = $db.GetType().InvokeMember('OpenView','InvokeMethod',$null,$db,@($q2))
$v2.GetType().InvokeMember('Execute','InvokeMethod',$null,$v2,$null)
$found = 0
$askpass = 0
$sidecar = 0
$libcef = 0
$icudtl = 0
$cefmeta = 0
while ($true) {
    $row = $v2.GetType().InvokeMember('Fetch','InvokeMethod',$null,$v2,$null)
    if ($null -eq $row) { break }
    $raw = $row.GetType().InvokeMember('StringData','GetProperty',$null,$row,@(1))
    $n = ($raw -split '\|')[-1]
    if ($n -eq 'zhuye-ssh-askpass.exe') { $askpass = 1; Write-Output ("ASKPASS=" + $n) }
    if ($n -eq 'zhuye-browser-host.exe') { $sidecar = 1; Write-Output ("SIDECAR=" + $n) }
    if ($n -eq 'libcef.dll') { $libcef = 1 }
    if ($n -eq 'icudtl.dat') { $icudtl = 1 }
    if ($n -eq 'runtime-meta.json') { $cefmeta = 1 }
    if ($n -match '(zhuye|ZhuYe).*\.exe$' -and $n -ne 'zhuye-ssh-askpass.exe' -and $n -ne 'zhuye-browser-host.exe') { $found = 1; Write-Output ("EXE=" + $n) }
}
Write-Output ("EXE_FOUND=" + $found)
Write-Output ("ASKPASS_FOUND=" + $askpass)
Write-Output ("CEF_FOUND=" + [int]($sidecar -eq 1 -and $libcef -eq 1 -and $icudtl -eq 1 -and $cefmeta -eq 1))
PSEOF
)
        psout=$(MSI_WIN="$msi_win" powershell -NoProfile -ExecutionPolicy Bypass -Command "$ps_script" 2>&1 | tr -d '\r')
        echo "$psout" | sed 's/^/         │ /'
        tpl_val=$(echo "$psout" | sed -n 's/^TEMPLATE=//p' | head -1)
        ver=$(echo "$psout" | sed -n 's/^VERSION=//p' | head -1)
        exe_found=$(echo "$psout" | sed -n 's/^EXE_FOUND=//p' | head -1)
        local askpass_found cef_found
        askpass_found=$(echo "$psout" | sed -n 's/^ASKPASS_FOUND=//p' | head -1)
        cef_found=$(echo "$psout" | sed -n 's/^CEF_FOUND=//p' | head -1)
        if [ "$exe_found" != "1" ]; then
            echo ".msi File 表中未找到主 exe(COM 只读路径)"
            return 1
        fi
        if [ "$askpass_found" != "1" ]; then
            echo ".msi File 表中未找到 zhuye-ssh-askpass.exe"
            return 1
        fi
        if [ "$cef_found" != "1" ]; then
            echo ".msi File 表中缺少内置 CEF 载荷(zhuye-browser-host.exe / libcef.dll / icudtl.dat / runtime-meta.json)"
            return 1
        fi
        if [ -n "$ver" ] && [ "$ver" != "$pkg_version" ]; then
            echo "ProductVersion=$ver ≠ Cargo.toml=$pkg_version"
            return 1
        fi
        if [ -n "$expected_tpl" ] && [[ "$tpl_val" != "$expected_tpl"* ]]; then
            echo ".msi Template='$tpl_val' ≠ 预期架构前缀 '${expected_tpl}'"
            return 1
        fi

        if windows_host_can_exec "$win_arch"; then
            # 管理解包路径 A:msiexec /a(服务参与,CI 上偶发挂死 —— 加看门狗,失败时依赖上方 COM 校验兜底)
            local dir windir
            dir=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-msi-audit.XXXXXX")
            windir=$(cygpath -w "$dir" 2>/dev/null || echo "$dir")
            echo "msiexec 管理映像解包(看门狗 180s)..."
            local started=$SECONDS
            if MSYS_NO_PATHCONV=1 run_with_timeout 180 msiexec /a "$msi_win" /qn TARGETDIR="$windir"; then
                echo "MSI ${CEF_SMOKE_LABEL:-optimized} 解包耗时 $((SECONDS - started)) 秒" >> "$RESULT_DIR/package-timing.log"
                local exe askpass_exe sidecar_exe libcef_dll icudtl_dat meta_json
                exe=$(find "$dir" -name 'zhuye-desktop*.exe' -o -name 'ZhuYe*.exe' 2>/dev/null | head -1)
                askpass_exe=$(find "$dir" -name 'zhuye-ssh-askpass.exe' 2>/dev/null | head -1)
                sidecar_exe=$(find "$dir" -name 'zhuye-browser-host.exe' 2>/dev/null | head -1)
                libcef_dll=$(find "$dir" -name 'libcef.dll' 2>/dev/null | head -1)
                icudtl_dat=$(find "$dir" -name 'icudtl.dat' 2>/dev/null | head -1)
                meta_json=$(find "$dir" -name 'runtime-meta.json' 2>/dev/null | head -1)
                if [ -z "$exe" ] || [ -z "$askpass_exe" ] || [ -z "$sidecar_exe" ] || [ -z "$libcef_dll" ] || [ -z "$icudtl_dat" ] || [ -z "$meta_json" ]; then
                    rm -rf "$dir"
                    echo ".msi 解包后缺少主 exe、zhuye-ssh-askpass.exe 或内置 CEF 载荷"
                    return 1
                fi
                if ! verify_windows_bin_pe "$exe" "$win_arch" "$pkg_version" \
                    || ! verify_windows_bin_pe "$askpass_exe" "$win_arch" "$pkg_version" \
                    || ! verify_windows_bin_pe "$sidecar_exe" "$win_arch" ""; then
                    rm -rf "$dir"
                    return 1
                fi
                if ! check_cef_smoke "$(cygpath -w "$sidecar_exe")" "$(cygpath -w "$(dirname "$libcef_dll")")"; then
                    rm -rf "$dir"; return 1
                fi
                rm -rf "$dir"
                echo ".msi 深度校验通过(msiexec 解包 + COM, arch=${win_arch:-unknown}, 版本 $pkg_version)"
                return 0
            fi
            rm -rf "$dir"
            if [ "${GATE_STRICT:-0}" = 1 ]; then
                echo ".msi 管理解包失败，无法验证内置浏览器"
                return 1
            fi
            echo ".msi 静态校验通过，管理解包失败"
            return 0
        fi
        echo ".msi 静态深度校验通过(交叉架构 arch=${win_arch:-unknown}, Template='${tpl_val}', 版本 $pkg_version)"
        return 0
    }
    tcase ".msi 深度校验(Template 架构 + 解包/COM 表 + exe 版本)" check_msi
    baseline_msi="$DIST_DIR/.baseline/msi/$(basename "$MSI_FILE")"
    if [ -f "$baseline_msi" ]; then
        check_baseline_msi() { local MSI_FILE="$baseline_msi" CEF_SMOKE_LABEL=baseline; export CEF_SMOKE_LABEL; check_msi; }
        tcase "基线 MSI 安装包与 CEF 对照" check_baseline_msi
    fi
    else
        tskip ".msi 深度校验(Template 架构 + 解包/COM 表 + exe 版本)" "缺 msiexec 或 powershell"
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
                local target="" root=""
                if [ -n "$DEB_FILE" ]; then
                    root=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-launch-deb.XXXXXX")
                    dpkg-deb -x "$DEB_FILE" "$root" 2>/dev/null
                    target="$root/usr/bin/zhuye-desktop"
                elif [ -n "$APPIMAGE_FILE" ]; then
                    target="$APPIMAGE_FILE"
                    chmod +x "$target" 2>/dev/null
                fi
                if [ -z "$target" ] || [ ! -e "$target" ]; then
                    echo "找不到可启动的二进制"
                    [ -n "$root" ] && rm -rf "$root"
                    return 1
                fi
                run_with_timeout 10 xvfb-run -a "$target"
                local rc=$?
                [ -n "$root" ] && rm -rf "$root"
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

if [ -s "$RESULT_DIR/package-timing.log" ] || [ -s "$RESULT_DIR/cef-smoke-timing.log" ]; then
    echo "── 安装包与浏览器耗时 ──"
    cat "$RESULT_DIR/package-timing.log" "$RESULT_DIR/cef-smoke-timing.log"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        {
            echo "### 安装包与浏览器耗时"
            echo '```'
            cat "$RESULT_DIR/package-timing.log" "$RESULT_DIR/cef-smoke-timing.log"
            echo '```'
        } >> "$GITHUB_STEP_SUMMARY"
    fi
fi
tfinish
