#!/usr/bin/env bash
# stage-cef-bundle.sh —— 跨平台内置 CEF 运行时定位、裁剪、装配与签名辅助函数（供 scripts/build.sh 复用）。

set -euo pipefail

STAGE_CEF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
STAGE_REPO_ROOT="$(cd "${STAGE_CEF_DIR}/.." && pwd)"
PINNED_CEF_VERSION_DEFAULT="158.0.7+g8900448+chromium-158.0.8127.108"

read_ipc_protocol_version() {
  python3 - "$STAGE_REPO_ROOT/crates/browser-ipc/src/lib.rs" <<'PY'
import pathlib, re, sys
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
m = re.search(r"pub\s+const\s+IPC_PROTOCOL_VERSION\s*:\s*u32\s*=\s*(\d+)\s*;", text)
if not m:
    raise SystemExit("ERROR: 未找到 IPC_PROTOCOL_VERSION 常量")
print(m.group(1))
PY
}

# 判定目录是否为可直接装配的完整 CEF 运行时（文件齐全且非空）。
# 仅凭单个 libcef.* 存在会误判：构建目录中常有链接/拷贝出的单个库文件，
# 故必须像 stage_cef_flat_bundle / stage_cef_macos_bundle 的硬校验那样逐项核对。
cef_runtime_dir_complete() {
  local platform="$1" dir="$2" item
  [ -n "$dir" ] && [ -d "$dir" ] || return 1
  case "$platform" in
    macos)
      local framework="${dir}/Chromium Embedded Framework.framework"
      [ -d "$framework" ] || return 1
      for item in "Chromium Embedded Framework" "Resources/icudtl.dat" "Resources/resources.pak" \
          "Resources/chrome_100_percent.pak" "Resources/chrome_200_percent.pak" \
          "Resources/en.lproj/locale.pak" "Libraries/libvk_swiftshader.dylib" "Libraries/vk_swiftshader_icd.json"; do
        [ -s "${framework}/${item}" ] || return 1
      done
      ;;
    windows)
      # CEF 158 minimal 发行包的 Release/ 与 Resources/ 已由 download-cef 扁平化到此目录：
      # 无 libEGL/libGLESv2（ANGLE 自 132 起静态链接进 libcef.dll）、无 locales/（语言包在
      # Resources/ 里由解压改名时成为 locales/*.pak）。按此真实布局核验，勿按老版 standard 包清单。
      for item in libcef.dll chrome_elf.dll vk_swiftshader.dll vk_swiftshader_icd.json \
          icudtl.dat resources.pak chrome_100_percent.pak chrome_200_percent.pak \
          v8_context_snapshot.bin locales/en-US.pak; do
        [ -s "${dir}/${item}" ] || return 1
      done
      ;;
    *)
      for item in libcef.so libvk_swiftshader.so vk_swiftshader_icd.json \
          icudtl.dat resources.pak chrome_100_percent.pak chrome_200_percent.pak \
          v8_context_snapshot.bin locales/en-US.pak; do
        [ -s "${dir}/${item}" ] || return 1
      done
      ;;
  esac
}

# 按目标架构优先级定位与当前编译目标完全匹配的 CEF 运行时目录（禁止跨架构混捡）。
# 候选根目录按「完整运行时优先」逐一核验：根目录自身完整时直接命中，否则才向下
# 深度搜索同完整性标准的子目录——避免浅层残缺副本（如构建目录中的单个 libcef.dll）
# 抢在真正的 SDK 之前被误选（CI 49601421130 Windows 打包腿实证）。
# 参数: <platform_slug: macos|linux|windows> <target_build_dir> <binary_dir> [explicit_override]
find_target_cef_dir() {
  local platform="$1" target_build_dir="$2" binary_dir="$3" explicit="${4:-}"
  local root cand cand_dir
  local roots=()
  [ -n "$explicit" ] && roots+=("$explicit")
  [ -n "${ZHUYE_CEF_DIR:-}" ] && roots+=("$ZHUYE_CEF_DIR")
  [ -n "${CEF_PATH:-}" ] && roots+=("$CEF_PATH")
  [ -d "$target_build_dir" ] && roots+=("$target_build_dir")
  [ -d "$binary_dir" ] && roots+=("$binary_dir")

  for root in "${roots[@]}"; do
    # GitHub Actions 的 CEF_PATH 在 Git Bash 中可能是原生 Windows 路径。
    if [ "$platform" = windows ] && command -v cygpath >/dev/null 2>&1; then
      root="$(cygpath -u "$root")" || continue
    fi
    [ -e "$root" ] || continue
    case "$platform" in
      macos)
        if cef_runtime_dir_complete macos "$root"; then
          printf '%s' "$root"; return 0
        fi
        cand="$(find "$root" -maxdepth 5 -type d -name "Chromium Embedded Framework.framework" 2>/dev/null | head -n 1 || true)"
        if [ -n "$cand" ]; then
          cand_dir="$(dirname "$cand")"
          if cef_runtime_dir_complete macos "$cand_dir"; then
            printf '%s' "$cand_dir"; return 0
          fi
        fi
        ;;
      windows)
        if cef_runtime_dir_complete windows "$root"; then
          printf '%s' "$root"; return 0
        fi
        cand="$(find "$root" -maxdepth 5 -type f -name "libcef.dll" 2>/dev/null | head -n 1 || true)"
        if [ -n "$cand" ]; then
          cand_dir="$(dirname "$cand")"
          if cef_runtime_dir_complete windows "$cand_dir"; then
            printf '%s' "$cand_dir"; return 0
          fi
        fi
        ;;
      *)
        if cef_runtime_dir_complete linux "$root"; then
          printf '%s' "$root"; return 0
        fi
        cand="$(find "$root" -maxdepth 5 -type f -name "libcef.so" 2>/dev/null | head -n 1 || true)"
        if [ -n "$cand" ]; then
          cand_dir="$(dirname "$cand")"
          if cef_runtime_dir_complete linux "$cand_dir"; then
            printf '%s' "$cand_dir"; return 0
          fi
        fi
        ;;
    esac
  done
  return 1
}

trim_cef_locales_dir() {
  local ldir="$1"
  [ -d "$ldir" ] || return 0
  find "$ldir" -maxdepth 1 -type f -name '*.pak' \
    ! -name 'en-US.pak' ! -name 'zh-CN.pak' ! -name 'zh-TW.pak' \
    ! -name 'ja.pak' ! -name 'ko.pak' -delete || true
}

write_cef_helper_plist() {
  local plist_path="$1" exe_name="$2" bundle_id="$3" version="$4"
  cat > "$plist_path" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>${exe_name}</string>
  <key>CFBundleExecutable</key><string>${exe_name}</string>
  <key>CFBundleIdentifier</key><string>${bundle_id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${exe_name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>LSEnvironment</key><dict><key>MallocNanoZone</key><string>0</string></dict>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
}

write_cef_runtime_meta() {
  local out_path="$1" release_ver="$2" cef_ver="$3" ipc_proto="$4" plat_slug="$5" sidecar_rel="$6" cef_rel="$7"
  python3 - "$out_path" "$release_ver" "$cef_ver" "$ipc_proto" "$plat_slug" "$sidecar_rel" "$cef_rel" <<'PY'
import json, pathlib, sys
out = pathlib.Path(sys.argv[1])
out.parent.mkdir(parents=True, exist_ok=True)
meta = {
    "releaseVersion": sys.argv[2],
    "cefVersion": sys.argv[3],
    "ipcProtocolVersion": int(sys.argv[4]),
    "platform": sys.argv[5],
    "source": "built-in",
    "sidecarRelPath": sys.argv[6],
    "cefRelPath": sys.argv[7],
    "cefOsr": True,
}
out.write_text(json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
PY
}

# 将 CEF + zhuye-browser-host + 5 个 Helper*.app 装配进 ZhuYe.app/Contents/Frameworks/ZhuyeBrowserHost.app。
stage_cef_macos_bundle() {
  local main_bin="$1" helper_bin="$2" cef_src_dir="$3" dest_frameworks_dir="$4"
  local app_version="$5" arch_slug="$6" signing_identity="${7:--}" cef_version="${8:-$PINNED_CEF_VERSION_DEFAULT}"
  [ -f "$main_bin" ] || { echo "ERROR: 缺少 Sidecar 二进制: ${main_bin}" >&2; return 1; }
  [ -f "$helper_bin" ] || helper_bin="$main_bin"
  [ -d "${cef_src_dir}/Chromium Embedded Framework.framework" ] || {
    echo "ERROR: CEF 目录缺少 Chromium Embedded Framework.framework: ${cef_src_dir}" >&2
    return 1
  }

  local item framework="${cef_src_dir}/Chromium Embedded Framework.framework"
  for item in "Chromium Embedded Framework" Resources/icudtl.dat Resources/resources.pak \
      Resources/chrome_100_percent.pak Resources/chrome_200_percent.pak \
      Resources/en.lproj/locale.pak Libraries/libvk_swiftshader.dylib Libraries/vk_swiftshader_icd.json; do
    [ -s "$framework/$item" ] || { echo "ERROR: CEF Framework 缺少 $item" >&2; return 1; }
  done
  local ipc_proto host_app suffix hname happ slug
  ipc_proto="$(read_ipc_protocol_version)"
  host_app="${dest_frameworks_dir}/ZhuyeBrowserHost.app"
  rm -rf "$host_app"
  mkdir -p "${host_app}/Contents/MacOS" "${host_app}/Contents/Frameworks" "${host_app}/Contents/Resources"

  install -m 0755 "$main_bin" "${host_app}/Contents/MacOS/zhuye-browser-host"
  write_cef_helper_plist "${host_app}/Contents/Info.plist" "zhuye-browser-host" "com.asketisch.zhuyedesktop.browserhost" "$app_version"

  if command -v ditto >/dev/null 2>&1; then
    ditto "${cef_src_dir}/Chromium Embedded Framework.framework" \
      "${host_app}/Contents/Frameworks/Chromium Embedded Framework.framework"
  else
    cp -R "${cef_src_dir}/Chromium Embedded Framework.framework" \
      "${host_app}/Contents/Frameworks/Chromium Embedded Framework.framework"
  fi

  for suffix in "Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)"; do
    hname="ZhuyeBrowserHost ${suffix}"
    happ="${host_app}/Contents/Frameworks/${hname}.app"
    mkdir -p "${happ}/Contents/MacOS"
    install -m 0755 "$helper_bin" "${happ}/Contents/MacOS/${hname}"
    slug="$(printf '%s' "$suffix" | tr ' ()' '---' | tr '[:upper:]' '[:lower:]' | tr -s '-' | sed 's/-$//')"
    write_cef_helper_plist "${happ}/Contents/Info.plist" "$hname" "com.asketisch.zhuyedesktop.browser-${slug}" "$app_version"
  done

  write_cef_runtime_meta \
    "${host_app}/Contents/Resources/runtime-meta.json" \
    "$app_version" "$cef_version" "$ipc_proto" "$arch_slug" \
    "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host" \
    "ZhuyeBrowserHost.app/Contents/Frameworks"

  if command -v codesign >/dev/null 2>&1; then
    codesign --force --sign "$signing_identity" "${host_app}/Contents/Frameworks/Chromium Embedded Framework.framework"
    for suffix in "Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)"; do
      codesign --force --sign "$signing_identity" "${host_app}/Contents/Frameworks/ZhuyeBrowserHost ${suffix}.app"
    done
    codesign --force --deep --sign "$signing_identity" "$host_app"
    codesign --verify --deep --strict "$host_app"
  fi
}

# 将双架构 macOS CEF.framework 合并为 Universal Mach-O 切片。
merge_universal_macos_cef() {
  local arm_dir="$1" x64_dir="$2" out_dir="$3"
  local arm_fw="${arm_dir}/Chromium Embedded Framework.framework"
  local x64_fw="${x64_dir}/Chromium Embedded Framework.framework"
  local out_fw="${out_dir}/Chromium Embedded Framework.framework"
  [ -d "$arm_fw" ] && [ -d "$x64_fw" ] || {
    echo "ERROR: Universal 打包内置 CEF 需要同时存在 arm64 与 x86_64 CEF 框架 (${arm_dir} / ${x64_dir})" >&2
    return 1
  }
  rm -rf "$out_fw"
  mkdir -p "$out_dir"
  cp -R "$arm_fw" "$out_fw"
  python3 - "$arm_fw" "$x64_fw" "$out_fw" <<'PY'
import pathlib, subprocess, sys
arm_fw, x64_fw, out_fw = map(pathlib.Path, sys.argv[1:4])
for p in arm_fw.rglob("*"):
    if not p.is_file() or p.is_symlink():
        continue
    rel = p.relative_to(arm_fw)
    other = x64_fw / rel
    if not other.is_file():
        continue
    desc = subprocess.check_output(["file", "-b", str(p)], text=True)
    if "Mach-O" in desc:
        subprocess.check_call(["lipo", "-create", str(p), str(other), "-output", str(out_fw / rel)])
PY
}

# 在 Linux / Windows 目标布局中平铺 CEF 运行时到 `<dest_bin_dir>/` 与 `<dest_cef_dir>/`。
stage_cef_flat_bundle() {
  local os_kind="$1" sidecar_bin="$2" cef_src_dir="$3" dest_bin_dir="$4" dest_cef_dir="$5"
  local app_version="$6" arch_slug="$7" cef_version="${8:-$PINNED_CEF_VERSION_DEFAULT}"
  [ -f "$sidecar_bin" ] || { echo "ERROR: 缺少 Sidecar 二进制: ${sidecar_bin}" >&2; return 1; }
  local ipc_proto item bin_name
  local required=(icudtl.dat resources.pak chrome_100_percent.pak chrome_200_percent.pak
                  v8_context_snapshot.bin locales/en-US.pak)
  if [ "$os_kind" = windows ]; then
    # CEF 158 minimal 无独立 libEGL/libGLESv2（ANGLE 已静态链接进 libcef.dll），不得再列为必需。
    required+=(libcef.dll chrome_elf.dll vk_swiftshader.dll vk_swiftshader_icd.json)
  else
    required+=(libcef.so libvk_swiftshader.so vk_swiftshader_icd.json)
  fi
  for item in "${required[@]}"; do
    [ -s "$cef_src_dir/$item" ] || { echo "ERROR: CEF 运行时缺少 $item" >&2; return 1; }
  done
  ipc_proto="$(read_ipc_protocol_version)"
  mkdir -p "$dest_bin_dir" "$dest_cef_dir"

  if [ "$os_kind" = "windows" ]; then
    bin_name="zhuye-browser-host.exe"
    install -m 0755 "$sidecar_bin" "${dest_bin_dir}/${bin_name}"
    for item in libcef.dll chrome_elf.dll d3dcompiler_47.dll dxcompiler.dll dxil.dll \
        vk_swiftshader.dll vk_swiftshader_icd.json vulkan-1.dll \
        icudtl.dat snapshot_blob.bin v8_context_snapshot.bin \
        resources.pak chrome_100_percent.pak chrome_200_percent.pak; do
      [ -e "${cef_src_dir}/${item}" ] && cp -a "${cef_src_dir}/${item}" "${dest_cef_dir}/"
    done
  else
    bin_name="zhuye-browser-host"
    install -m 0755 "$sidecar_bin" "${dest_bin_dir}/${bin_name}"
    for item in libcef.so libvk_swiftshader.so vk_swiftshader_icd.json \
        libvulkan.so.1 icudtl.dat snapshot_blob.bin v8_context_snapshot.bin \
        resources.pak chrome_100_percent.pak chrome_200_percent.pak chrome-sandbox; do
      [ -e "${cef_src_dir}/${item}" ] && cp -a "${cef_src_dir}/${item}" "${dest_cef_dir}/"
    done
  fi

  if [ -d "${cef_src_dir}/locales" ]; then
    rm -rf "${dest_cef_dir}/locales"
    cp -a "${cef_src_dir}/locales" "${dest_cef_dir}/locales"
    trim_cef_locales_dir "${dest_cef_dir}/locales"
  fi

  write_cef_runtime_meta \
    "${dest_cef_dir}/runtime-meta.json" \
    "$app_version" "$cef_version" "$ipc_proto" "$arch_slug" "$bin_name" "cef"
}

# 为 Windows WiX (.msi v3/v4) 生成任意目录树的 `<Directory>` 与 `<ComponentGroup>` XML 片段，
# 保证 `.msi` 完整打包 `cef\` 与可选内置 `plugins\` 子树。
emit_tree_wix_fragments() {
  local src_stage_dir="$1" win_root="$2" mode="${3:-v3}" root_dir_id="$4" dir_name="$5" comp_group_id="$6" id_prefix="$7" out_dir_xml="$8" out_group_xml="$9"
  python3 - "$src_stage_dir" "$win_root" "$mode" "$root_dir_id" "$dir_name" "$comp_group_id" "$id_prefix" "$out_dir_xml" "$out_group_xml" <<'PY'
import hashlib, pathlib, sys
from xml.sax.saxutils import escape

root = pathlib.Path(sys.argv[1])
win_root = sys.argv[2].rstrip("\\/")
mode = sys.argv[3]
root_dir_id = sys.argv[4]
dir_name = sys.argv[5]
comp_group_id = sys.argv[6]
id_prefix = sys.argv[7]
out_dir_xml = pathlib.Path(sys.argv[8])
out_group_xml = pathlib.Path(sys.argv[9])

dir_ids: dict[tuple[str, ...], str] = {(): root_dir_id}
subdirs: set[tuple[str, ...]] = set()
comp_lines: list[str] = [f'    <ComponentGroup Id="{escape(comp_group_id)}">']

for idx, p in enumerate(sorted(root.rglob("*"))):
    if not p.is_file():
        continue
    rel = p.relative_to(root)
    parent = rel.parent.parts
    for i in range(1, len(parent) + 1):
        sub = parent[:i]
        subdirs.add(sub)
        if sub not in dir_ids:
            h = hashlib.sha1("/".join(sub).encode("utf-8")).hexdigest()[:8]
            dir_ids[sub] = f"{id_prefix}SubDir_{h}"
    digest = hashlib.sha1(rel.as_posix().encode("utf-8")).hexdigest()[:8]
    cid = f"{id_prefix}Comp_{idx}_{digest}"
    fid = f"{id_prefix}File_{idx}_{digest}"
    did = dir_ids[parent]
    win_src = escape(win_root + "\\" + "\\".join(rel.parts))
    win_name = escape(p.name)
    comp_lines.append(f'      <Component Id="{cid}" Directory="{did}" Guid="*">')
    comp_lines.append(f'        <File Id="{fid}" Name="{win_name}" Source="{win_src}" KeyPath="yes" />')
    comp_lines.append('      </Component>')

comp_lines.append('    </ComponentGroup>')

def render_tree(prefix: tuple[str, ...], indent: str) -> list[str]:
    children = sorted(s for s in subdirs if len(s) == len(prefix) + 1 and s[:-1] == prefix)
    res = []
    for ch in children:
        sub_children = render_tree(ch, indent + "  ")
        if sub_children:
            res.append(f'{indent}<Directory Id="{dir_ids[ch]}" Name="{escape(ch[-1])}">')
            res.extend(sub_children)
            res.append(f'{indent}</Directory>')
        else:
            res.append(f'{indent}<Directory Id="{dir_ids[ch]}" Name="{escape(ch[-1])}" />')
    return res

dir_lines = [f'        <Directory Id="{escape(root_dir_id)}" Name="{escape(dir_name)}">'] + render_tree((), "          ") + ['        </Directory>']

out_dir_xml.write_text("\n".join(dir_lines) + "\n", encoding="utf-8")
out_group_xml.write_text("\n".join(comp_lines) + "\n", encoding="utf-8")
PY
}

# 兼容包装：为 CEF 运行时目录生成 WiX `CEFDIR` 与 `CefComponents` 片段。
emit_cef_wix_fragments() {
  emit_tree_wix_fragments "$1" "$2" "${3:-v3}" "CEFDIR" "cef" "CefComponents" "Cef" "$4" "$5"
}
