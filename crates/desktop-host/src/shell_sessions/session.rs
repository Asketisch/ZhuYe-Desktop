//! 单个运行中的常驻 Shell 会话与跨平台进程树终止实现。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use tokio::process::Child;
use tokio::sync::{Mutex as AsyncMutex, watch};

use super::output::{OutputBuffer, OutputDelta, append_bounded, pump_stream};

/// Windows Job Object 句柄 —— `ShellSession` 整树终止的实现载体。
///
/// 创建时设 `KILL_ON_JOB_CLOSE`：会话 `kill()` 走 `terminate()`（整树立即终止，
/// 孙进程即使父死也杀得到）；句柄 drop 关闭时作业内残存进程一并终止。
/// 任何一步 FFI 失败 → `None`，行为降级为仅杀直接子进程。
#[cfg(windows)]
struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for JobHandle {}

#[cfg(windows)]
impl JobHandle {
    fn create_kill_on_close() -> Arc<std::sync::Mutex<Option<JobHandle>>> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        let slot = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                tracing::warn!("CreateJobObjectW 失败：shell kill 降级为仅杀直接子进程");
                None
            } else {
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const std::ffi::c_void,
                    std::mem::size_of_val(&info) as u32,
                );
                if ok == 0 {
                    CloseHandle(job);
                    tracing::warn!("SetInformationJobObject 失败：shell kill 降级为仅杀直接子进程");
                    None
                } else {
                    Some(JobHandle(job))
                }
            }
        };
        Arc::new(std::sync::Mutex::new(slot))
    }

    /// 把已 spawn 的进程挂进作业；此后它衍生的一切子进程自动是成员。
    fn assign(&mut self, pid: u32) {
        if pid == 0 {
            return;
        }
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };
        unsafe {
            let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                tracing::warn!(pid, "OpenProcess 失败：shell kill 降级为仅杀直接子进程");
                return;
            }
            if AssignProcessToJobObject(self.0, process) == 0 {
                tracing::warn!(
                    pid,
                    "AssignProcessToJobObject 失败：kill 降级为仅杀直接子进程"
                );
            }
            CloseHandle(process);
        }
    }

    /// 整树终止（异步发起；直接子进程随后由 `start_kill` 幂等收尾）。
    fn terminate(&mut self) -> bool {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        unsafe { TerminateJobObject(self.0, u32::MAX) != 0 }
    }
}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE：关句柄即清场。
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// 一个运行中的 shell 会话。
pub struct ShellSession {
    #[cfg_attr(not(test), allow(dead_code))]
    pub id: String,
    #[allow(dead_code)]
    pub command: String,
    /// 子进程句柄（kill / try_wait 用；监视任务回收退出的进程）。
    pub child: Arc<AsyncMutex<Option<Child>>>,
    /// 输出缓冲（pump 任务写，消费方读增量）。
    pub output: Arc<Mutex<OutputBuffer>>,
    #[cfg_attr(not(test), allow(dead_code))]
    stdin: Arc<AsyncMutex<Option<tokio::process::ChildStdin>>>,
    signal: watch::Sender<u64>,
    kill_requested: AtomicBool,
    /// Unix：独立进程组 ID（与首进程 PID 相等）。
    ///
    /// 修复原因/依据：watcher 在首进程退出后会 take 走 `self.child`，保留仍有存活后代的 pgid
    /// 供 `kill` / `remove` 清理孤儿孙进程；若组内已无成员（`kill(-pgid, 0) != 0`）则立即清空防复用误杀。
    #[cfg(unix)]
    pgid: Arc<Mutex<Option<i32>>>,
    /// Windows：会话的 Job Object（整树终止句柄；与 Unix 进程组对等）。
    #[cfg(windows)]
    job: Arc<std::sync::Mutex<Option<JobHandle>>>,
}

impl ShellSession {
    /// 启动一个 shell 会话：spawn 子进程 + 两条 pump 任务（分块容错解码，退出后写 exit code）。
    pub fn spawn(
        id: String,
        argv: Vec<String>,
        cwd: &std::path::Path,
        env_clear: bool,
    ) -> std::io::Result<Self> {
        if argv.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "shell command must not be empty",
            ));
        }
        let mut command = tokio::process::Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(cwd)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .stdin(std::process::Stdio::piped())
            .kill_on_drop(true);
        // 为整条命令创建独立进程组，终止时可以一并清理普通子进程；
        // Windows 用 Job Object 达成同一语义（成员关系挂进程，父死杀得到）。
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        let job = JobHandle::create_kill_on_close();
        if env_clear {
            // 与框架其它 spawn 子进程一致：不继承宿主凭据。
            command.env_clear();
            command.env("HOME", std::env::var("HOME").unwrap_or_default());
            command.env("PATH", std::env::var("PATH").unwrap_or_default());
            // Windows 运行时候选变量：缺 SystemRoot 时 CRT 程序在输出前即崩溃。
            #[cfg(windows)]
            for key in [
                "SystemRoot",
                "windir",
                "ComSpec",
                "PATHEXT",
                "USERPROFILE",
                "TEMP",
                "TMP",
                "APPDATA",
                "LOCALAPPDATA",
                "HOMEDRIVE",
                "HOMEPATH",
            ] {
                if let Ok(value) = std::env::var(key) {
                    command.env(key, value);
                }
            }
        }
        let mut child = command.spawn()?;
        #[cfg(unix)]
        let pgid = Arc::new(Mutex::new(child.id().and_then(|id| i32::try_from(id).ok())));
        #[cfg(windows)]
        {
            let mut job_slot = job.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(handle) = job_slot.as_mut() {
                handle.assign(child.id().unwrap_or(0));
            }
        }
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let stdin = child.stdin.take().expect("piped");

        let (signal, _) = watch::channel(0u64);
        let session = Self {
            id,
            command: argv.join(" "),
            child: Arc::new(AsyncMutex::new(Some(child))),
            output: Arc::new(Mutex::new(OutputBuffer::default())),
            stdin: Arc::new(AsyncMutex::new(Some(stdin))),
            signal,
            kill_requested: AtomicBool::new(false),
            #[cfg(unix)]
            pgid,
            #[cfg(windows)]
            job,
        };

        // 两条 pump：有界分块读取并容错解码。
        pump_stream(stdout, session.output.clone(), session.signal.clone(), true);
        pump_stream(
            stderr,
            session.output.clone(),
            session.signal.clone(),
            false,
        );

        // 退出监视：try_wait 轮询（50ms；不在锁内 await），退出码写入缓冲并广播 watch 信号。
        let child_lock = session.child.clone();
        let out_buf = session.output.clone();
        let exit_sig = session.signal.clone();
        #[cfg(unix)]
        let pgid_ref = session.pgid.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                let mut guard = child_lock.lock().await;
                let Some(child) = guard.as_mut() else {
                    break; // 句柄已被移除。
                };
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let code = status.code().unwrap_or(-1);
                        let mut buf = out_buf.lock();
                        buf.exit_code = Some(code);
                        buf.seq += 1;
                        let OutputBuffer {
                            stdout,
                            stdout_dropped,
                            ..
                        } = &mut *buf;
                        append_bounded(stdout, stdout_dropped, &format!("\n[exit {code}]\n"));
                        guard.take();
                        #[cfg(unix)]
                        {
                            let mut pg = pgid_ref.lock();
                            if let Some(p) = *pg
                                && unsafe { libc::kill(-p, 0) != 0 }
                            {
                                *pg = None;
                            }
                        }
                        drop(buf);
                        exit_sig.send_modify(|n| *n = n.wrapping_add(1));
                        break;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        out_buf.lock().exit_code = Some(-1);
                        guard.take();
                        #[cfg(unix)]
                        {
                            let mut pg = pgid_ref.lock();
                            if let Some(p) = *pg
                                && unsafe { libc::kill(-p, 0) != 0 }
                            {
                                *pg = None;
                            }
                        }
                        exit_sig.send_modify(|n| *n = n.wrapping_add(1));
                        break;
                    }
                }
            }
        });

        Ok(session)
    }

    /// 订阅输出与退出状态变更信号（用于零轮询事件驱动消费）。
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.signal.subscribe()
    }

    /// 写 stdin（会话可能已退出 → `Ok(false)`）。
    #[cfg(test)]
    pub async fn write_stdin(&self, input: &str) -> std::io::Result<bool> {
        use tokio::io::AsyncWriteExt;
        let mut guard = self.stdin.lock().await;
        let Some(stdin) = guard.as_mut() else {
            return Ok(false);
        };
        stdin.write_all(input.as_bytes()).await?;
        stdin.flush().await?;
        Ok(true)
    }

    /// 取走增量输出，并返回进程是否已退出。
    pub fn read_delta(&self) -> (OutputDelta, bool) {
        let mut buf = self.output.lock();
        let mut stdout = std::mem::take(&mut buf.stdout);
        let mut stderr = std::mem::take(&mut buf.stderr);
        let stdout_dropped = std::mem::take(&mut buf.stdout_dropped);
        let stderr_dropped = std::mem::take(&mut buf.stderr_dropped);
        if stdout_dropped > 0 {
            stdout.insert_str(0, &format!("[stdout 已丢弃 {stdout_dropped} 字节]\n"));
        }
        if stderr_dropped > 0 {
            stderr.insert_str(0, &format!("[stderr 已丢弃 {stderr_dropped} 字节]\n"));
        }
        (
            OutputDelta {
                stdout,
                stderr,
                exit_code: buf.exit_code,
                seq: buf.seq,
            },
            buf.exit_code.is_some(),
        )
    }

    /// 零轮询阻塞等待进程退出或输出匹配指定正则（超时仍保持后台进程存活）。
    #[cfg(test)]
    pub async fn wait_for(
        &self,
        pattern: Option<&str>,
        timeout: std::time::Duration,
    ) -> Result<(OutputDelta, bool, bool, bool), String> {
        let re = match pattern.map(str::trim).filter(|p| !p.is_empty()) {
            Some(pat) => Some(regex::Regex::new(pat).map_err(|e| format!("invalid pattern: {e}"))?),
            None => None,
        };
        let mut rx = self.signal.subscribe();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let _ = rx.borrow_and_update();
            let (exited, matched) = {
                let buf = self.output.lock();
                let is_exited = buf.exit_code.is_some();
                let is_matched = re
                    .as_ref()
                    .is_some_and(|r| r.is_match(&buf.stdout) || r.is_match(&buf.stderr));
                (is_exited, is_matched)
            };
            if exited || matched {
                let (delta, exited_now) = self.read_delta();
                return Ok((delta, exited_now, matched, false));
            }
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(deadline) => {
                    let (delta, exited_now) = self.read_delta();
                    return Ok((delta, exited_now, false, true));
                }
                changed = rx.changed() => {
                    if changed.is_err() {
                        let (delta, exited_now) = self.read_delta();
                        return Ok((delta, exited_now, false, false));
                    }
                }
            }
        }
    }

    /// 终止会话进程及其进程树，返回是否仍有存活进程被终止。
    pub async fn kill(&self) -> bool {
        // 先拿 child 锁与 watcher 同步回收状态，但不再以 guard.as_mut().is_some() 为前提：
        // 即使直接子进程已退出（child 已被 take 置 None），持久化的 pgid / JobHandle 仍代表存活的后代进程组。
        let mut guard = self.child.lock().await;
        if self.kill_requested.swap(true, Ordering::AcqRel) {
            return false;
        }
        #[cfg(unix)]
        let killed = {
            let pg = self.pgid.lock().take();
            if let Some(pgid) = pg {
                // 修复原因/依据：此前在 guard.as_mut() 为 None 时直接返回 false，导致首进程退出后
                // 仍在后台运行的同进程组孙进程无法被 `kill` / `remove` 清理。
                unsafe { libc::kill(-pgid, libc::SIGKILL) == 0 }
            } else {
                guard.as_mut().is_some_and(|c| c.start_kill().is_ok())
            }
        };
        #[cfg(not(unix))]
        let killed = {
            // 先作业整树终止（孙进程一并），再杀尚存的直接子进程（幂等）。
            let job_killed = self
                .job
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .is_some_and(|handle| handle.terminate());
            let child_killed = guard.as_mut().is_some_and(|c| c.start_kill().is_ok());
            job_killed || child_killed
        };
        if !killed {
            self.kill_requested.store(false, Ordering::Release);
            return false;
        }
        true
    }
}

impl Drop for ShellSession {
    fn drop(&mut self) {
        // 修复原因/依据：若调用方或会话池未显式调用 kill()/remove() 即丢弃会话，
        // Unix 进程组会继续残留在后台成为孤儿进程。
        #[cfg(unix)]
        {
            if !self.kill_requested.swap(true, Ordering::AcqRel) {
                let pg = self.pgid.lock().take();
                if let Some(pgid) = pg {
                    unsafe {
                        libc::kill(-pgid, libc::SIGKILL);
                    }
                } else if let Ok(mut guard) = self.child.try_lock()
                    && let Some(ref mut child) = *guard
                {
                    let _ = child.start_kill();
                }
            }
        }
        // Windows 侧通过 JobHandle::drop（KILL_ON_JOB_CLOSE）随结构体销毁整树回收。
    }
}
