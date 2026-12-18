//! 常驻 Shell 会话池：按会话 ID 托管长驻命令进程，支持有界增量输出与整树清理。
//!
//! 桌面宿主侧自有实现（原由 `zhuye_shell` 提供）：提供启动、流式读增量输出、按 ID 终止及满配额淘汰。

mod output;
mod session;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;

pub use session::ShellSession;

/// 默认最大活跃 shell 会话数，防止长期运行期间无限堆积子进程。
pub const DEFAULT_MAX_SESSIONS: usize = 64;

/// 常驻 Shell 会话池（id → 会话，线程安全）。
pub struct ShellSessions {
    processes: Mutex<HashMap<String, Arc<ShellSession>>>,
    seq: AtomicU64,
    max_sessions: usize,
}

impl Default for ShellSessions {
    fn default() -> Self {
        Self {
            processes: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
            max_sessions: DEFAULT_MAX_SESSIONS,
        }
    }
}

impl ShellSessions {
    /// 构造指定并发会话上限的会话池（下限为 1，便于测试与配额控制）。
    ///
    /// 仅 `cfg(unix)` 的会话池测试调用；Windows 上若无条件编译即为死代码
    /// （本模块是 `pub(crate)`，`pub` 方法不对外可达，`warnings = "deny"` 会判错）。
    #[cfg(all(test, unix))]
    pub fn with_max_sessions(max_sessions: usize) -> Self {
        Self {
            max_sessions: max_sessions.max(1),
            ..Self::default()
        }
    }

    /// 满容量时优先淘汰已退出的旧会话（按 id 升序淘汰最早会话），避免僵尸记录占满配额。
    fn gc_exited_until_below_cap(map: &mut HashMap<String, Arc<ShellSession>>, cap: usize) {
        if map.len() < cap {
            return;
        }
        let mut exited_ids: Vec<String> = map
            .iter()
            .filter(|(_, sess)| sess.output.lock().exit_code.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        exited_ids.sort();
        for id in exited_ids {
            if map.len() < cap {
                break;
            }
            map.remove(&id);
        }
    }

    /// spawn 并注册新会话，id 自动分配为 `sh-<8hex>`。
    pub fn run(
        &self,
        argv: Vec<String>,
        cwd: &std::path::Path,
        env_clear: bool,
    ) -> std::io::Result<Arc<ShellSession>> {
        {
            let mut map = self.processes.lock();
            Self::gc_exited_until_below_cap(&mut map, self.max_sessions);
            if map.len() >= self.max_sessions {
                return Err(std::io::Error::other(format!(
                    "shell session limit reached ({})",
                    self.max_sessions
                )));
            }
        }
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let id = format!("sh-{:08x}", n);
        let session = Arc::new(ShellSession::spawn(id.clone(), argv, cwd, env_clear)?);
        let inserted = {
            let mut map = self.processes.lock();
            Self::gc_exited_until_below_cap(&mut map, self.max_sessions);
            if map.len() >= self.max_sessions {
                false
            } else {
                map.insert(id, session.clone());
                true
            }
        };
        if !inserted {
            drop(session);
            return Err(std::io::Error::other(format!(
                "shell session limit reached ({})",
                self.max_sessions
            )));
        }
        Ok(session)
    }

    /// 关闭全部仍在池中的会话并终止其进程树。
    ///
    /// 调用方同 `with_max_sessions`：仅 `cfg(unix)` 测试，故同样只在 unix 的测试构建中编译。
    #[cfg(all(test, unix))]
    pub async fn shutdown(&self) {
        let sessions: Vec<Arc<ShellSession>> = {
            let mut map = self.processes.lock();
            map.drain().map(|(_, sess)| sess).collect()
        };
        for sess in sessions {
            sess.kill().await;
        }
    }

    /// 按 id 读取会话句柄（不移除）。
    pub fn get(&self, id: &str) -> Option<Arc<ShellSession>> {
        self.processes.lock().get(id).cloned()
    }

    /// 列出全部活跃会话 id。
    pub fn list(&self) -> Vec<String> {
        self.processes.lock().keys().cloned().collect()
    }

    /// 移除会话（先 kill）：返回 `None`（不存在）或 `Some(killed)`。
    pub async fn remove_with_status(&self, id: &str) -> Option<bool> {
        let session = self.processes.lock().remove(id)?;
        Some(session.kill().await)
    }

    /// 移除会话（先 kill），返回会话原本是否存在。
    pub async fn remove(&self, id: &str) -> bool {
        self.remove_with_status(id).await.is_some()
    }
}
