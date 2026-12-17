//! 上游 `zhuye-agent` submodule 版本单一事实源（SSOT）与 CLI 跨平台产物解析。
//!
//! 职责：
//! - 编译期嵌入 `zhuye-agent/Cargo.toml`，解析 `[workspace.package].version` 作为锁定版本；
//! - 统一映射 6 大上游发布目标 triple（Linux x64/arm64、macOS arm64/x64、Windows x64/arm64）；
//! - 解析 `zhuye --version` 输出并判定本机/远端 CLI 是否与 submodule 协议一致；
//! - 定义版本号锁定策略（`CliPinPolicy`）与 SSH 引导策略（`BootstrapStrategy`）。

use serde::{Deserialize, Serialize};

/// 上游 `zhuye-agent` CLI GitHub 仓库。
pub const UPSTREAM_CLI_REPO: &str = "Asketisch/ZhuYe";

/// 编译期嵌入上游 `zhuye-agent/Cargo.toml`，避免与桌面端双写版本号产生漂移。
const RAW_SUBMODULE_CARGO_TOML: &str = include_str!("../../../../zhuye-agent/Cargo.toml");

#[derive(Debug, Deserialize)]
struct SubmoduleCargoManifest {
    #[serde(default)]
    package: Option<SubmodulePkgMeta>,
    #[serde(default)]
    workspace: Option<SubmoduleWorkspace>,
}

#[derive(Debug, Deserialize)]
struct SubmoduleWorkspace {
    #[serde(default)]
    package: Option<SubmodulePkgMeta>,
}

#[derive(Debug, Deserialize)]
struct SubmodulePkgMeta {
    #[serde(default)]
    version: Option<String>,
}

/// 从 `Cargo.toml` 原文解析上游 submodule 版本号（去除前导 `v`）。
pub fn parse_submodule_version_from_cargo_toml(raw: &str) -> Option<String> {
    let parsed: SubmoduleCargoManifest = toml::from_str(raw).ok()?;
    let ver = parsed
        .workspace
        .and_then(|w| w.package)
        .and_then(|p| p.version)
        .or_else(|| parsed.package.and_then(|p| p.version))?;
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    (!clean.is_empty()).then(|| clean.to_string())
}

/// 返回编译期嵌入的 `zhuye-agent` submodule 版本号（如 `"0.1.27"`）。
pub fn upstream_submodule_version() -> &'static str {
    static VER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VER.get_or_init(|| {
        parse_submodule_version_from_cargo_toml(RAW_SUBMODULE_CARGO_TOML)
            .unwrap_or_else(|| "0.1.27".to_string())
    })
}

/// 返回编译期嵌入的 `zhuye-agent` submodule 发布标签（如 `"v0.1.27"`）。
pub fn upstream_submodule_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("v{}", upstream_submodule_version()))
}

/// 上游 CLI 版本锁定策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliPinPolicy {
    /// 优先下载与 `zhuye-agent` submodule 同版本的 Release（未发布该 tag 时自动回退 `latest`）。
    #[default]
    SubmodulePinned,
    /// 严格仅使用与 submodule 同版本的 Release，不回退 `latest`。
    SubmoduleStrict,
    /// 始终追踪上游 `releases/latest`。
    TrackLatest,
}

/// SSH 远端缺失/旧版 `zhuye` CLI 时的下载分发策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BootstrapStrategy {
    /// 命中本地缓存时直接由桌面端推送；否则先远端安装，失败立即自动切换桌面端 `gh-proxy` 中继兜底。
    #[default]
    Auto,
    /// 优先由桌面端通过 `gh-proxy` 下载校验缓存并经 SSH `stdin` 推送安装（内网/中国大陆推荐）。
    DesktopRelayFirst,
    /// 仅在远端执行脚本安装（不走桌面端中继）。
    RemoteOnly,
}

/// 上游预编译 `zhuye` CLI 归档格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliArchiveKind {
    /// Linux / 通用 `.tar.gz`。
    TarGz,
    /// macOS `.dmg` 安装镜像。
    Dmg,
    /// Windows `.zip` 压缩包。
    Zip,
}

/// 归一化后的 CLI 目标平台信息（覆盖 Linux / macOS / Windows 6 大官方发布目标）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTargetPlatform {
    /// 操作系统标识（`"Linux"` / `"Darwin"` / `"Windows"`）。
    pub os: String,
    /// 架构标识（`"x86_64"` / `"aarch64"`）。
    pub arch: String,
    /// Rust 目标三元组（如 `"aarch64-apple-darwin"`）。
    pub triple: String,
    /// macOS DMG 架构标签（`"arm64"` / `"x86_64"`）。
    pub dmg_arch: String,
    /// 目标是否 macOS。
    pub is_darwin: bool,
    /// 目标是否 Windows。
    pub is_windows: bool,
}

impl CliTargetPlatform {
    /// 返回当前桌面宿主机对应的目标平台。
    pub fn current_host() -> Option<Self> {
        let arch = match std::env::consts::ARCH {
            "x86_64" | "amd64" => "x86_64",
            "aarch64" | "arm64" => "aarch64",
            _ => return None,
        };
        match std::env::consts::OS {
            "linux" => Some(Self::linux(arch)),
            "macos" => Some(Self::darwin(arch)),
            "windows" => Some(Self::windows(arch)),
            _ => None,
        }
    }

    /// 构造 Linux 目标平台描述。
    pub fn linux(arch: &str) -> Self {
        Self {
            os: "Linux".into(),
            arch: arch.into(),
            triple: format!("{arch}-unknown-linux-gnu"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: false,
            is_windows: false,
        }
    }

    /// 构造 macOS 目标平台描述。
    pub fn darwin(arch: &str) -> Self {
        Self {
            os: "Darwin".into(),
            arch: arch.into(),
            triple: format!("{arch}-apple-darwin"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: true,
            is_windows: false,
        }
    }

    /// 构造 Windows 目标平台描述。
    pub fn windows(arch: &str) -> Self {
        Self {
            os: "Windows".into(),
            arch: arch.into(),
            triple: format!("{arch}-pc-windows-msvc"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: false,
            is_windows: true,
        }
    }

    /// 根据远端探测输出的 `OS` 与 `ARCH` 解析目标平台。
    pub fn from_uname(os_raw: &str, arch_raw: &str) -> Result<Self, (Option<i32>, String)> {
        let arch = match arch_raw.trim() {
            "x86_64" | "amd64" | "AMD64" => "x86_64",
            "aarch64" | "arm64" | "ARM64" => "aarch64",
            other => {
                return Err((
                    Some(5),
                    format!(
                        "远端架构 `{other}` 暂无上游产物: 上游 Release 仅提供 x86_64 / aarch64 构建"
                    ),
                ));
            }
        };
        let os_clean = os_raw.trim();
        if os_clean.eq_ignore_ascii_case("Linux") {
            Ok(Self::linux(arch))
        } else if os_clean.eq_ignore_ascii_case("Darwin") {
            Ok(Self::darwin(arch))
        } else if os_clean.eq_ignore_ascii_case("Windows")
            || os_clean.eq_ignore_ascii_case("Windows_NT")
            || os_clean.starts_with("MINGW")
            || os_clean.starts_with("MSYS")
            || os_clean.starts_with("CYGWIN")
        {
            Ok(Self::windows(arch))
        } else {
            Err((
                Some(4),
                format!("远端 OS `{os_clean}` 不支持: zhuye 远端运行支持 Linux / macOS / Windows"),
            ))
        }
    }

    /// 按版本标签生成默认资产文件名（用于无 `SHA256SUMS.txt` 回退时拼装 URL）。
    pub fn default_asset_name(&self, version: &str) -> String {
        let ver = version.trim().trim_start_matches(['v', 'V']);
        if self.is_darwin {
            format!("zhuye-{ver}-{}-apple-darwin.dmg", self.dmg_arch)
        } else if self.is_windows {
            format!("zhuye-{ver}-{}.zip", self.triple)
        } else {
            format!("zhuye-{ver}-{}.tar.gz", self.triple)
        }
    }

    /// 可执行文件名（Windows 为 `zhuye.exe`，Unix 为 `zhuye`）。
    pub fn binary_filename(&self) -> &'static str {
        if self.is_windows {
            "zhuye.exe"
        } else {
            "zhuye"
        }
    }
}

/// 从 `SHA256SUMS.txt` 条目列表中匹配目标平台的 CLI 主程序资产 `(filename, sha256, archive_kind)`。
pub fn select_cli_asset_from_sums<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    platform: &CliTargetPlatform,
) -> Option<(String, String, CliArchiveKind)> {
    let mut list: Vec<(&str, &str)> = entries
        .into_iter()
        .filter(|(name, _)| name.starts_with("zhuye-") && !name.starts_with("zhuye-plugin-"))
        .collect();
    list.sort_by(|a, b| a.0.cmp(b.0));

    let tar_suffix = format!("-{}.tar.gz", platform.triple);
    if let Some((name, sha)) = list.iter().find(|(n, _)| n.ends_with(&tar_suffix)) {
        return Some(((*name).into(), (*sha).into(), CliArchiveKind::TarGz));
    }
    if platform.is_darwin {
        let dmg_suffix = format!("-{}-apple-darwin.dmg", platform.dmg_arch);
        if let Some((name, sha)) = list.iter().find(|(n, _)| n.ends_with(&dmg_suffix)) {
            return Some(((*name).into(), (*sha).into(), CliArchiveKind::Dmg));
        }
    }
    if platform.is_windows {
        let zip_suffix = format!("-{}.zip", platform.triple);
        if let Some((name, sha)) = list.iter().find(|(n, _)| n.ends_with(&zip_suffix)) {
            return Some(((*name).into(), (*sha).into(), CliArchiveKind::Zip));
        }
    }
    None
}

/// 从 `zhuye --version` 的输出中提取规范化版本号（如 `"zhuye 0.1.27"` → `Some("0.1.27")`）。
pub fn parse_cli_version_output(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        for tok in trimmed.split_whitespace() {
            let clean = tok.trim_start_matches(['v', 'V']);
            let core = clean.split(['-', '+']).next().unwrap_or("");
            let mut parts = core.split('.');
            let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            if parts.next().is_none()
                && !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && a.chars().all(|ch| ch.is_ascii_digit())
                && b.chars().all(|ch| ch.is_ascii_digit())
                && c.chars().all(|ch| ch.is_ascii_digit())
            {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// 比较核心 SemVer 三元组是否一致（例如 `"0.1.27"` 与 `"0.1.27-9-g38269f1c"` 视为同版本系列）。
pub fn is_cli_version_compatible(installed: &str, expected: &str) -> bool {
    fn core_tuple(v: &str) -> Option<(u64, u64, u64)> {
        let clean = v.trim().trim_start_matches(['v', 'V']);
        let core = clean.split(['-', '+']).next()?;
        let mut p = core.split('.');
        let major = p.next()?.parse().ok()?;
        let minor = p.next()?.parse().ok()?;
        let patch = p.next()?.parse().ok()?;
        Some((major, minor, patch))
    }
    match (core_tuple(installed), core_tuple(expected)) {
        (Some(a), Some(b)) => a == b,
        _ => installed.trim() == expected.trim(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn embedded_submodule_version_matches_disk_cargo_toml() {
        let disk_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../zhuye-agent/Cargo.toml");
        let raw = std::fs::read_to_string(&disk_path).expect("读取 zhuye-agent/Cargo.toml");
        let disk_ver = parse_submodule_version_from_cargo_toml(&raw).expect("解析版本");
        assert_eq!(upstream_submodule_version(), disk_ver);
        assert_eq!(upstream_submodule_tag(), format!("v{disk_ver}"));
    }

    #[test]
    fn platform_mapping_and_sums_selection_cover_all_six_targets() {
        let sums = [
            ("zhuye-0.1.27-x86_64-unknown-linux-gnu.tar.gz", "aa"),
            ("zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz", "bb"),
            ("zhuye-0.1.27-arm64-apple-darwin.dmg", "cc"),
            ("zhuye-0.1.27-x86_64-apple-darwin.dmg", "dd"),
            ("zhuye-0.1.27-x86_64-pc-windows-msvc.zip", "ee"),
            ("zhuye-0.1.27-aarch64-pc-windows-msvc.zip", "ff"),
            ("zhuye-plugin-kms-0.1.0-x86_64-pc-windows-msvc.zip", "zz"),
        ];
        for (plat, expect_file) in [
            (
                CliTargetPlatform::linux("x86_64"),
                "zhuye-0.1.27-x86_64-unknown-linux-gnu.tar.gz",
            ),
            (
                CliTargetPlatform::linux("aarch64"),
                "zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz",
            ),
            (
                CliTargetPlatform::darwin("aarch64"),
                "zhuye-0.1.27-arm64-apple-darwin.dmg",
            ),
            (
                CliTargetPlatform::darwin("x86_64"),
                "zhuye-0.1.27-x86_64-apple-darwin.dmg",
            ),
            (
                CliTargetPlatform::windows("x86_64"),
                "zhuye-0.1.27-x86_64-pc-windows-msvc.zip",
            ),
            (
                CliTargetPlatform::windows("aarch64"),
                "zhuye-0.1.27-aarch64-pc-windows-msvc.zip",
            ),
        ] {
            let (name, _, _) = select_cli_asset_from_sums(sums, &plat).expect("应命中对应目标产物");
            assert_eq!(name, expect_file);
        }
    }

    #[test]
    fn cli_version_parser_and_compatibility_check() {
        assert_eq!(
            parse_cli_version_output("zhuye 0.1.27\n"),
            Some("0.1.27".into())
        );
        assert_eq!(
            parse_cli_version_output("zhuye-cli v0.1.26"),
            Some("0.1.26".into())
        );
        assert!(is_cli_version_compatible("0.1.27", "0.1.27"));
        assert!(is_cli_version_compatible("0.1.27-9-g38269f1c", "0.1.27"));
        assert!(!is_cli_version_compatible("0.1.26", "0.1.27"));
    }
}
