//! 用户动态快捷键覆盖层（`$ZHUYE_HOME/keymaps.json`）与冲突检测。

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// 从 `$ZHUYE_HOME/keymaps.json` 读取用户自定义改键映射（`command_id -> key_chord`）。
pub fn load_user_keymaps() -> BTreeMap<String, String> {
    match zhuye_config::paths::data_path(&["keymaps.json"]) {
        Some(path) => load_keymaps_from(&path),
        None => BTreeMap::new(),
    }
}

/// 从指定路径读取键位覆盖表（缺失或非法 JSON 时安全返回空表）。
pub fn load_keymaps_from(path: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<BTreeMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

/// 检测同一快捷键组合被多个命令重复占用的冲突列表。
pub fn detect_keymap_conflicts(bindings: &BTreeMap<String, String>) -> Vec<(String, Vec<String>)> {
    let mut by_chord: HashMap<String, Vec<String>> = HashMap::new();
    for (cmd, chord) in bindings {
        let norm = chord.trim().to_ascii_lowercase();
        if !norm.is_empty() {
            by_chord.entry(norm).or_default().push(cmd.clone());
        }
    }
    by_chord
        .into_iter()
        .filter_map(|(chord, mut cmds)| {
            if cmds.len() > 1 {
                cmds.sort();
                Some((chord, cmds))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicate_chords_case_insensitively() {
        let mut map = BTreeMap::new();
        map.insert("a.cmd".into(), "Cmd-Shift-P".into());
        map.insert("b.cmd".into(), "cmd-shift-p".into());
        map.insert("c.cmd".into(), "Cmd-1".into());
        let conflicts = detect_keymap_conflicts(&map);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].0, "cmd-shift-p");
        assert_eq!(conflicts[0].1, vec!["a.cmd", "b.cmd"]);
    }
}
