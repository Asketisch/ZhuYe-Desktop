//! Windows 子进程无控制台窗口辅助（统一注入 `CREATE_NO_WINDOW`，防止 GUI 进程闪出终端黑窗）。

/// Windows `CREATE_NO_WINDOW` 进程创建标志：防止 GUI 宿主拉起控制台工具时短暂弹出黑窗。
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 为 `std::process::Command` 在 Windows 注入 `CREATE_NO_WINDOW`。
pub(crate) fn apply_windows_no_window_std(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// 为 `tokio::process::Command` 在 Windows 注入 `CREATE_NO_WINDOW`。
pub(crate) fn apply_windows_no_window_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    let _ = cmd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_no_window_helpers_configure_std_and_tokio_commands() {
        let mut std_cmd = std::process::Command::new("git");
        apply_windows_no_window_std(&mut std_cmd);
        assert_eq!(std_cmd.get_program(), "git");

        let mut tokio_cmd = tokio::process::Command::new("git");
        apply_windows_no_window_tokio(&mut tokio_cmd);
        assert_eq!(tokio_cmd.as_std().get_program(), "git");

        #[cfg(windows)]
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
    }
}
