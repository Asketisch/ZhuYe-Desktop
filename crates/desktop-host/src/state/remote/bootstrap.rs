//! 远端 zhuye CLI 一键安装(bootstrap)。
//!
//! 经 ssh 拉起远端 `sh`,把 POSIX 安装脚本经 stdin 送入执行:探测 OS/架构 →
//! 优先经 `gh-proxy.com` 拉取 `SHA256SUMS.txt` 或探测 tag → 下载并校验
//! `zhuye-<版本>-<triple>.(tar.gz|dmg)`(curl/wget 自适应)→ 装到 `~/.local/bin`(免 sudo)
//! → 自验 `--version`。当远端无出站网络或无 `curl`/`wget` 时，自动由桌面端通过
//! `gh-proxy.com` 下载校验后经 SSH `stdin` 推送安装。

use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::UnboundedSender;

use crate::domain::download_mirrors::{DownloadAccelerationOptions, MirrorMode};

use super::bootstrap_relay::{RemoteConnectStage, install_via_desktop_relay_with_accel};
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{SshCommandOpts, prepare_ssh_command_with_opts, spawn_error_message};
use super::{MinimalAgent, RemoteHost};

/// 上游 ZhuYe 仓库的 GitHub Release 基址(bootstrap 下载源)。
const RELEASE_BASE: &str = "https://github.com/Asketisch/ZhuYe/releases/latest";

/// bootstrap 退出码 → 可行动错误文案(脚本按约定码退出)。
pub fn exit_message(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(4) => "远端 OS 不支持:zhuye 远端运行时目前支持 Linux / macOS".to_string(),
        Some(5) => {
            "远端架构暂无上游产物:上游 Release 仅提供 x86_64 / aarch64 的 Linux 与 macOS 构建"
                .to_string()
        }
        Some(6) => "无法解析或下载上游最新版本:远端需 curl/wget 且能访问 gh-proxy.com 或 GitHub Releases(或手动安装后重试)".to_string(),
        Some(7) => "远端缺少 curl / wget,无法下载安装包;请先在远端安装 curl 后重试".to_string(),
        Some(code) => format!(
            "远端安装失败(退出码 {code}):{};可手动执行:curl -fsSL https://gh-proxy.com/{RELEASE_BASE}/download/latest 或直连 {RELEASE_BASE}/download/latest 后安装 zhuye",
            stderr.lines().last().unwrap_or("")
        ),
        None => format!(
            "远端安装进程异常终止:{}",
            stderr.lines().last().unwrap_or("")
        ),
    }
}

/// 生成面向全球及中国大陆的远端 bootstrap 安装脚本（POSIX sh，默认以 `gh-proxy.com` 为首选并保留直连与 `ghfast.top` 回退）。
///
/// 支持 Linux `.tar.gz` 与 macOS `.dmg`（`hdiutil attach` 无头挂载提取），并优先经 `SHA256SUMS.txt` 匹配资产与校验 SHA-256。
pub fn script_with_accel(opts: &DownloadAccelerationOptions) -> String {
    fn sanitize_proxy_prefix(raw: Option<&str>) -> Option<String> {
        let s = raw?.trim();
        if !(s.starts_with("https://") || s.starts_with("http://")) {
            return None;
        }
        if s.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '"' | '$' | ';' | '`' | '\\' | '|' | '&' | '<' | '>' | '(' | ')'
                )
        }) {
            return None;
        }
        let clean = s.trim_end_matches('/');
        Some(format!("{clean}/"))
    }

    fn build_shell_prefix_lists(opts: &DownloadAccelerationOptions) -> (String, String) {
        let custom = sanitize_proxy_prefix(opts.custom_mirror.as_deref());
        let mut meta = Vec::<String>::new();
        let mut asset = Vec::<String>::new();
        let push_unique = |list: &mut Vec<String>, item: &str| {
            if !list.iter().any(|x| x == item) {
                list.push(item.to_string());
            }
        };

        match opts.mode {
            MirrorMode::AutoFailover => {
                if let Some(c) = custom.as_deref() {
                    push_unique(&mut meta, c);
                    push_unique(&mut asset, c);
                }
                push_unique(&mut meta, "https://gh-proxy.com/");
                push_unique(&mut meta, "__DIRECT__");
                push_unique(&mut asset, "https://gh-proxy.com/");
                push_unique(&mut asset, "__DIRECT__");
                push_unique(&mut asset, "https://ghfast.top/");
            }
            MirrorMode::DirectFirst => {
                push_unique(&mut meta, "__DIRECT__");
                push_unique(&mut asset, "__DIRECT__");
                if let Some(c) = custom.as_deref() {
                    push_unique(&mut meta, c);
                    push_unique(&mut asset, c);
                }
                push_unique(&mut meta, "https://gh-proxy.com/");
                push_unique(&mut asset, "https://gh-proxy.com/");
                push_unique(&mut asset, "https://ghfast.top/");
            }
            MirrorMode::CustomOnly => {
                if let Some(c) = custom.as_deref() {
                    push_unique(&mut meta, c);
                    push_unique(&mut asset, c);
                }
                if meta.is_empty() {
                    push_unique(&mut meta, "__DIRECT__");
                    push_unique(&mut asset, "__DIRECT__");
                }
            }
        }

        let fmt = |items: Vec<String>| -> String {
            items
                .into_iter()
                .map(|s| format!("\"{s}\""))
                .collect::<Vec<_>>()
                .join(" ")
        };
        (fmt(meta), fmt(asset))
    }

    let (meta_prefixes, asset_prefixes) = build_shell_prefix_lists(opts);
    let template = r#"set -eu
OS=$(uname -s)
ARCH=$(uname -m)
case "$ARCH" in
  x86_64|amd64) ARCH=x86_64; DMG_ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64; DMG_ARCH=arm64 ;;
  *) echo "zhuye-bootstrap: unsupported arch: $ARCH" >&2; exit 5 ;;
esac
case "$OS" in
  Linux) TRIPLE="$ARCH-unknown-linux-gnu" ;;
  Darwin) TRIPLE="$ARCH-apple-darwin" ;;
  *) echo "zhuye-bootstrap: unsupported os: $OS" >&2; exit 4 ;;
esac
BASE="https://github.com/Asketisch/ZhuYe/releases/latest"
SUMS="https://github.com/Asketisch/ZhuYe/releases/latest/download/SHA256SUMS.txt"
ATOM="https://github.com/Asketisch/ZhuYe/releases.atom"
API="https://api.github.com/repos/Asketisch/ZhuYe/releases/latest"
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
  echo "zhuye-bootstrap: need curl or wget on the remote host" >&2
  exit 7
fi
fetch_stdout() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --connect-timeout 6 --max-time 15 "$1" 2>/dev/null || true
  else
    wget -qO- --timeout=15 --tries=2 "$1" 2>/dev/null || true
  fi
}
sha256_check_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print tolower($1)}'
  else
    echo ""
  fi
}
is_html_file() {
  head -c 64 "$1" 2>/dev/null | tr '[:upper:]' '[:lower:]' | grep -qE '^[[:space:]]*(<!doctype|<html)'
}
ASSET=""
EXPECTED_SHA=""
DL_URL=""
for P in __ASSET_PREFIXES__; do
  PREFIX=""
  [ "$P" != "__DIRECT__" ] && PREFIX="$P"
  BODY=$(fetch_stdout "${PREFIX}${SUMS}")
  [ -n "$BODY" ] || continue
  if [ "$OS" = "Linux" ]; then
    LINE=$(printf '%s\n' "$BODY" | awk -v suf="-${TRIPLE}.tar.gz" '
      length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ {
        f=$2; sub(/^\*/, "", f)
        if (index(f, "zhuye-") == 1 && index(f, "zhuye-plugin-") == 0 && index(f, "/") == 0 && length(f) > length(suf) && substr(f, length(f)-length(suf)+1) == suf) {
          print tolower($1), f; exit
        }
      }')
  else
    LINE=$(printf '%s\n' "$BODY" | awk -v s1="-${TRIPLE}.tar.gz" -v s2="-${DMG_ARCH}-apple-darwin.dmg" '
      length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ {
        f=$2; sub(/^\*/, "", f)
        if (index(f, "zhuye-") == 1 && index(f, "zhuye-plugin-") == 0 && index(f, "/") == 0) {
          if (length(f) > length(s1) && substr(f, length(f)-length(s1)+1) == s1) { print tolower($1), f; exit }
          if (length(f) > length(s2) && substr(f, length(f)-length(s2)+1) == s2) { print tolower($1), f; exit }
        }
      }')
  fi
  if [ -n "$LINE" ]; then
    EXPECTED_SHA=${LINE%% *}
    ASSET=${LINE#* }
    DL_URL="https://github.com/Asketisch/ZhuYe/releases/latest/download/$ASSET"
    break
  fi
done
TAG=""
if [ -z "$ASSET" ]; then
  for P in __META_PREFIXES__; do
    PREFIX=""
    [ "$P" != "__DIRECT__" ] && PREFIX="$P"
    BODY=$(fetch_stdout "${PREFIX}${ATOM}")
    TAG=$(printf '%s\n' "$BODY" | sed -n 's|.*/releases/tag/\(v[^"<]*\).*|\1|p' | head -n 1)
    [ -n "$TAG" ] && break
  done
  if [ -z "$TAG" ] && command -v curl >/dev/null 2>&1; then
    for P in __META_PREFIXES__; do
      PREFIX=""
      [ "$P" != "__DIRECT__" ] && PREFIX="$P"
      TAG_URL=$(curl -fsSLI --connect-timeout 6 --max-time 12 -o /dev/null -w '%{url_effective}' "${PREFIX}${BASE}" 2>/dev/null || true)
      case "$TAG_URL" in
        */tag/*)
          TAG=${TAG_URL##*/tag/}
          TAG=${TAG%%\?*}
          ;;
      esac
      [ -n "$TAG" ] && break
    done
  fi
  if [ -z "$TAG" ]; then
    for P in __META_PREFIXES__; do
      PREFIX=""
      [ "$P" != "__DIRECT__" ] && PREFIX="$P"
      BODY=$(fetch_stdout "${PREFIX}${API}")
      TAG=$(printf '%s\n' "$BODY" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
      [ -n "$TAG" ] && break
    done
  fi
  if [ -z "$TAG" ]; then
    echo "zhuye-bootstrap: cannot resolve latest tag (need curl + GitHub/gh-proxy.com access)" >&2
    exit 6
  fi
  VER=${TAG#v}
  if [ "$OS" = "Linux" ]; then
    ASSET="zhuye-$VER-$TRIPLE.tar.gz"
  else
    ASSET="zhuye-$VER-$DMG_ARCH-apple-darwin.dmg"
  fi
  DL_URL="https://github.com/Asketisch/ZhuYe/releases/download/$TAG/$ASSET"
fi
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-bootstrap.XXXXXX")
cleanup() {
  if [ -d "$TMP/mnt" ]; then hdiutil detach "$TMP/mnt" -force -quiet >/dev/null 2>&1 || true; fi
  rm -rf "$TMP"
}
trap cleanup EXIT
PKG="$TMP/pkg"
OK=0
for P in __ASSET_PREFIXES__; do
  PREFIX=""
  [ "$P" != "__DIRECT__" ] && PREFIX="$P"
  URL="${PREFIX}${DL_URL}"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --connect-timeout 10 --speed-limit 16384 --speed-time 15 --max-time 240 "$URL" -o "$PKG" || true
  else
    wget -q --timeout=15 --tries=2 "$URL" -O "$PKG" || true
  fi
  if [ -s "$PKG" ] && ! is_html_file "$PKG"; then
    if [ -n "$EXPECTED_SHA" ]; then
      GOT_SHA=$(sha256_check_file "$PKG")
      if [ -n "$GOT_SHA" ] && [ "$GOT_SHA" != "$EXPECTED_SHA" ]; then
        rm -f "$PKG"
        continue
      fi
    fi
    case "$ASSET" in
      *.tar.gz)
        if tar -tzf "$PKG" >/dev/null 2>&1; then
          OK=1
          break
        fi
        ;;
      *.dmg)
        if hdiutil verify "$PKG" >/dev/null 2>&1; then
          OK=1
          break
        fi
        ;;
    esac
  fi
  rm -f "$PKG"
done
if [ "$OK" -ne 1 ] || [ ! -s "$PKG" ]; then
  echo "zhuye-bootstrap: failed to download $ASSET from all mirrors" >&2
  exit 6
fi
mkdir -p "$HOME/.local/bin"
case "$ASSET" in
  *.dmg)
    mkdir -p "$TMP/mnt"
    hdiutil attach -nobrowse -readonly -mountpoint "$TMP/mnt" "$PKG" >/dev/null
    SRC_BIN="$TMP/mnt/zhuye"
    [ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP/mnt" -maxdepth 2 -type f -name zhuye | head -n 1)
    [ -n "$SRC_BIN" ] || { echo "zhuye-bootstrap: binary missing inside dmg" >&2; exit 1; }
    install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
    ;;
  *)
    tar xzf "$PKG" -C "$TMP"
    STEM=${ASSET%.tar.gz}
    SRC_BIN="$TMP/$STEM/zhuye"
    [ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP" -maxdepth 3 -type f -name zhuye | head -n 1)
    [ -n "$SRC_BIN" ] || { echo "zhuye-bootstrap: binary missing inside archive" >&2; exit 1; }
    install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
    ;;
esac
"$HOME/.local/bin/zhuye" --version
"#;
    template
        .replace("__META_PREFIXES__", &meta_prefixes)
        .replace("__ASSET_PREFIXES__", &asset_prefixes)
}

async fn run_remote_bootstrap_script(
    host: &RemoteHost,
    password: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> Result<String, (Option<i32>, String)> {
    let kh = ensure_host_trusted_for_cli(host)
        .await
        .map_err(|e| (None, e))?;
    let opts = SshCommandOpts {
        known_hosts_file: kh,
        strict_host_key: None,
        ..Default::default()
    };
    let opts = SshCommandOpts {
        strict_host_key: opts.known_hosts_file.as_ref().map(|_| "yes"),
        ..opts
    };
    let (mut command, bin, askpass_guard) =
        prepare_ssh_command_with_opts(host, "exec sh", password, opts).map_err(|e| (None, e))?;
    let payload = script_with_accel(accel);
    let mut child = command
        .spawn()
        .map_err(|e| (None, spawn_error_message(&bin, e)))?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| (None, "ssh 子进程无 stdin".to_string()))?;
        stdin
            .write_all(payload.as_bytes())
            .await
            .map_err(|e| (None, format!("写入安装脚本失败: {e}")))?;
        // drop 关闭 stdin:远端 sh 读到 EOF 才会退出。
    }
    let out = tokio::time::timeout(Duration::from_secs(300), child.wait_with_output())
        .await
        .map_err(|_| (Some(6), "远端安装脚本执行超时".to_string()))?
        .map_err(|e| (None, format!("等待安装进程失败: {e}")))?;
    drop(askpass_guard);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        let code = out.status.code();
        return Err((code, exit_message(code, &stderr)));
    }
    let version = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string();
    Ok(version)
}

/// 远端一键安装 zhuye CLI（显式注入加速配置版本，供单测隔离与进度转发共用）。
pub async fn run_with_accel_and_progress(
    agent: &MinimalAgent,
    host: &RemoteHost,
    password: Option<&str>,
    accel: &DownloadAccelerationOptions,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> Result<String, String> {
    let _ = agent;
    if let Some(tx) = progress_tx {
        let _ = tx.send(RemoteConnectStage::InstallingCli { relay: false });
    }
    match run_remote_bootstrap_script(host, password, accel).await {
        Ok(ver) => Ok(ver),
        Err((Some(6 | 7), remote_err)) => {
            tracing::warn!(
                target: "zhuye_remote",
                host = %host.name,
                %remote_err,
                "远端直连镜像安装失败，切换为桌面端经 gh-proxy.com 下载中继"
            );
            if let Some(tx) = progress_tx {
                let _ = tx.send(RemoteConnectStage::InstallingCli { relay: true });
            }
            install_via_desktop_relay_with_accel(host, password, accel)
                .await
                .map_err(|relay_err| format!("{remote_err}；桌面端中继亦失败: {relay_err}"))
        }
        Err((_, msg)) => Err(msg),
    }
}

/// 远端一键安装 zhuye CLI（支持实时阶段回调，且当远端无出站网络或缺少 curl/wget 时自动切桌面端 `gh-proxy.com` 中继推送）。
pub async fn run_with_password_and_progress(
    agent: &MinimalAgent,
    host: &RemoteHost,
    password: Option<&str>,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> Result<String, String> {
    let accel = crate::services::download::global_accel_options();
    run_with_accel_and_progress(agent, host, password, &accel, progress_tx).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_covers_platform_detect_download_and_install() {
        let script = script_with_accel(&DownloadAccelerationOptions::default());
        assert!(script.contains("ARCH-unknown-linux-gnu"));
        assert!(script.contains("apple-darwin"));
        assert!(script.contains("DMG_ARCH=arm64"));
        assert!(script.contains("unsupported arch"));
        assert!(script.contains("https://github.com/Asketisch/ZhuYe/releases/latest"));
        assert!(script.contains(
            "https://github.com/Asketisch/ZhuYe/releases/latest/download/SHA256SUMS.txt"
        ));
        assert!(
            script.contains("https://github.com/Asketisch/ZhuYe/releases/download/$TAG/$ASSET")
        );
        assert!(script.contains("zhuye-$VER-$TRIPLE.tar.gz"));
        assert!(script.contains("zhuye-$VER-$DMG_ARCH-apple-darwin.dmg"));
        assert!(script.contains(r#"for P in "https://gh-proxy.com/" "__DIRECT__"; do"#));
        assert!(script.contains(
            r#"for P in "https://gh-proxy.com/" "__DIRECT__" "https://ghfast.top/"; do"#
        ));
        assert!(script.contains("tar -tzf"));
        assert!(script.contains("hdiutil attach"));
        assert!(script.contains("$HOME/.local/bin/zhuye"));
        assert!(script.contains("install -m 0755"));
        assert!(script.contains("--version"));
        assert!(script.contains("command -v curl"));
        assert!(script.contains("exit 7"));

        let direct = script_with_accel(&DownloadAccelerationOptions {
            mode: MirrorMode::DirectFirst,
            custom_mirror: None,
        });
        assert!(direct.contains(r#"for P in "__DIRECT__" "https://gh-proxy.com/""#));

        let sanitized = script_with_accel(&DownloadAccelerationOptions {
            mode: MirrorMode::CustomOnly,
            custom_mirror: Some("https://bad.example.com/$(rm -rf)".into()),
        });
        assert!(!sanitized.contains("$(rm"));
    }

    #[cfg(unix)]
    #[test]
    fn generated_script_passes_posix_sh_syntax_check() {
        let mut child = std::process::Command::new("sh")
            .arg("-n")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write as _;
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(script_with_accel(&DownloadAccelerationOptions::default()).as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn exit_messages_are_actionable() {
        assert!(exit_message(Some(4), "").contains("Linux / macOS"));
        assert!(exit_message(Some(5), "").contains("x86_64"));
        assert!(exit_message(Some(6), "").contains("GitHub"));
        assert!(exit_message(Some(7), "").contains("curl"));
        let generic = exit_message(Some(1), "curl: (22) 404");
        assert!(generic.contains("404") && generic.contains("手动"));
        assert!(exit_message(None, "").contains("异常终止"));
    }
}
