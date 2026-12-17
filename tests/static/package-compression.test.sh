#!/usr/bin/env bash
# 验证实际打包脚本压缩选择与缺失 CEF 资源的拒绝行为。
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$ROOT/tests/lib.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
suite_begin "package-compression"
check_dmg_plan() {
    local output
    output=$(bash "$ROOT/scripts/build.sh" --dry-run --bundles=app,dmg --compare-compression)
    [[ "$output" == *'-format UDZO'* && "$output" == *'-format ULMO'* ]]
}
check_other_platforms_plan() {
    mkdir -p "$tmp/mock"
    cat > "$tmp/mock/uname" <<'MOCK'
#!/usr/bin/env bash
if [ "${1:-}" = -m ]; then echo "${PACKAGE_TEST_ARCH:-x86_64}"; else echo "$PACKAGE_TEST_OS"; fi
MOCK
    chmod +x "$tmp/mock/uname"
    local output
    output=$(PACKAGE_TEST_OS=Linux PATH="$tmp/mock:$PATH" bash "$ROOT/scripts/build.sh" --dry-run --bundles=deb,appimage --compare-compression)
    [[ "$output" == *'dpkg-deb -Zxz -z9'* && "$output" == *'--mksquashfs-opt=19'* ]] || return 1
    output=$(PACKAGE_TEST_OS=Linux PACKAGE_TEST_ARCH=aarch64 PATH="$tmp/mock:$PATH" bash "$ROOT/scripts/build.sh" --dry-run --bundles=deb,appimage --compare-compression)
    [[ "$output" == *'_arm64.deb'* && "$output" == *'_aarch64.AppImage'* && "$output" == *'dpkg-deb -Zxz -z9'* && "$output" == *'--mksquashfs-opt=19'* ]] || return 1
    output=$(PACKAGE_TEST_OS=MINGW64_NT-10.0 PATH="$tmp/mock:$PATH" bash "$ROOT/scripts/build.sh" --dry-run --bundles=setup,msi --compare-compression)
    [[ "$output" == *'Compression=lzma2/ultra64'* && "$output" == *'CompressionLevel="high"'* ]]
}
tcase "Linux 和 Windows 打包计划包含压缩参数" check_other_platforms_plan
_write_fake_windows_cef() {
    local dir="$1"
    mkdir -p "$dir/locales"
    local item
    # 按 CEF 158 minimal 真实布局造假 SDK：无 libEGL/libGLESv2（ANGLE 已静态链接进 libcef.dll）。
    for item in libcef.dll chrome_elf.dll vk_swiftshader.dll vk_swiftshader_icd.json \
        icudtl.dat resources.pak chrome_100_percent.pak chrome_200_percent.pak \
        v8_context_snapshot.bin locales/en-US.pak; do
        printf sdk > "$dir/$item"
    done
}
check_windows_cef_path() {
    (
        source "$ROOT/scripts/stage-cef-bundle.sh"
        mkdir -p "$tmp/sdk/158.0.7/cef_windows_x86_64" "$tmp/build" "$tmp/cygpath"
        _write_fake_windows_cef "$tmp/sdk/158.0.7/cef_windows_x86_64"
        printf incomplete > "$tmp/build/libcef.dll"
        cat > "$tmp/cygpath/cygpath" <<'MOCK'
#!/usr/bin/env bash
if [ "$2" = 'C:\cef-cache' ]; then printf '%s\n' "$MOCK_CEF_ROOT"; else printf '%s\n' "$2"; fi
MOCK
        chmod +x "$tmp/cygpath/cygpath"
        local found
        found=$(MOCK_CEF_ROOT="$tmp/sdk" PATH="$tmp/cygpath:$PATH" CEF_PATH='C:\cef-cache' \
            find_target_cef_dir windows "$tmp/build" "$tmp/build")
        [ "$found" = "$tmp/sdk/158.0.7/cef_windows_x86_64" ]
        # 构建目录里仅有单个 libcef.dll 的残缺副本不得被当作完整运行时（CI 49601421130 实证）：
        # 无任何完整 SDK 时必须整体未命中，让上层 Fail-Closed 而不是误选残缺目录。
        if find_target_cef_dir windows "$tmp/build" "$tmp/build" >/dev/null 2>&1; then
            echo "残缺构建目录被误判为完整 CEF 运行时"
            return 1
        fi
    )
}
tcase "Windows 原生 CEF 路径优先于不完整构建目录" check_windows_cef_path
check_missing_resources() {
    (
        source "$ROOT/scripts/stage-cef-bundle.sh"
        touch "$tmp/host"
        if stage_cef_flat_bundle linux "$tmp/host" "$tmp" "$tmp/out" "$tmp/out/cef" 1 linux64 >/dev/null 2>&1; then
            echo "不完整 CEF 被错误接受"
            return 1
        fi
        [ ! -e "$tmp/out/cef/runtime-meta.json" ]
    )
}
check_offline_missing_sdk() {
    local output
    if output=$(CEF_PATH="$tmp/missing" bash "$ROOT/scripts/build.sh" --offline --bundles=app 2>&1); then
        echo "缺失 SDK 时离线构建错误地成功"
        return 1
    fi
    [[ "$output" == *'离线 CEF SDK 不完整或版本不匹配'* ]]
}
check_smaller_package_selection() {
    (
        eval "$(sed -n '/^package_with_comparison() {/,/^}$/p' "$ROOT/scripts/build.sh")"
        BUNDLE_ROOT="$tmp/bundles"
        COMPARE_COMPRESSION=true
        DRY_RUN=false
        fake_builder() {
            mkdir -p "$1"
            package_path="$1/fixture"
            if [ "$2" = baseline ]; then
                printf "12345" > "$package_path"
            else
                printf "%s" "$optimized" > "$package_path"
            fi
        }
        optimized="123456789"
        package_with_comparison fake_builder >/dev/null
        [ "$(cat "$BUNDLE_ROOT/fixture")" = "12345" ] || return 1
        optimized="12"
        package_with_comparison fake_builder >/dev/null
        [ "$(cat "$BUNDLE_ROOT/fixture")" = "12" ]
    )
}
tcase "压缩对照保留较小产物" check_smaller_package_selection
if [ "$(uname -s)" = Darwin ]; then
    tcase "macOS 对照包含两种压缩格式" check_dmg_plan
    tcase "离线构建缺失 SDK 时失败" check_offline_missing_sdk
    check_failed_sidecar() {
        if python3 "$ROOT/tests/artifact/cef_smoke.py" /usr/bin/false "$tmp" >/dev/null 2>&1; then
            echo "已退出的 Sidecar 被误判为通过"
            return 1
        fi
    }
    tcase "失效 Sidecar 不得通过浏览器测试" check_failed_sidecar
fi
check_missing_macos_resources() {
    (
        source "$ROOT/scripts/stage-cef-bundle.sh"
        mkdir -p "$tmp/mac/Chromium Embedded Framework.framework"
        touch "$tmp/mac-host" "$tmp/mac-helper"
        if stage_cef_macos_bundle "$tmp/mac-host" "$tmp/mac-helper" "$tmp/mac" "$tmp/mac-out" 1 macosarm64 >/dev/null 2>&1; then
            echo "不完整 CEF Framework 被错误接受"
            return 1
        fi
    )
}
tcase "缺少 CEF 核心资源时拒绝打包" check_missing_resources
tcase "缺少 macOS Framework 资源时拒绝打包" check_missing_macos_resources
tfinish
