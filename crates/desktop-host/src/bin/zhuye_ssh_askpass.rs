//! 烛夜桌面 SSH 密码认证辅助二进制（替代受 `cmd.exe` 元字符与 `CreateProcess` 限制影响的 `.cmd`）。
//!
//! OpenSSH（含 Win32-OpenSSH 与 Git OpenSSH）经 `SSH_ASKPASS` 拉起本程序；
//! 密码仅通过仅驻留内存的 `ZHUYE_SSH_ASKPASS_SECRET` 环境变量传递并原样写回 stdout。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;

const ASKPASS_SECRET_ENV: &str = "ZHUYE_SSH_ASKPASS_SECRET";

fn main() {
    let Ok(secret) = std::env::var(ASKPASS_SECRET_ENV) else {
        eprintln!("{ASKPASS_SECRET_ENV} is not set");
        std::process::exit(1);
    };
    let clean = secret.trim_end_matches(['\r', '\n']);
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{clean}").is_err() || out.flush().is_err() {
        std::process::exit(1);
    }
}
