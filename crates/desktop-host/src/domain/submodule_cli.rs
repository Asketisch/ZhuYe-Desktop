//! 上游 `zhuye-agent` submodule 版本单一事实源（SSOT）与 CLI 跨平台产物解析。
//!
//! 通用目标平台模型与 SemVer 版本比较已收敛至 [`zhuye_remote_ipc`]，此处保留
//! `zhuye-agent/Cargo.toml` 编译期嵌入与资产名匹配辅助。

use serde::Deserialize;
pub use zhuye_remote_ipc::{
    BootstrapStrategy, CliArchiveKind, CliPinPolicy, CliTargetPlatform, is_cli_version_compatible,
    parse_cli_version_output,
};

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
