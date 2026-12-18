//! `shell_sessions` 单元测试：有界缓冲、分块解码、增量消费与跨平台进程组清理。

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::watch;

use super::ShellSessions;
use super::output::{MAX_BUFFER_BYTES, OutputBuffer, append_bounded, pump_stream};
// 仅 `drop_terminates_running_process_group_on_unix`（cfg(unix)）直接命名该类型；
// 无条件导入在 Windows 上是未使用导入（`warnings = "deny"`）。
#[cfg(unix)]
use super::ShellSession;

#[test]
fn buffer_is_bounded_and_counts_discarded_utf8() {
    let mut output = String::new();
    let mut dropped = 0;
    append_bounded(&mut output, &mut dropped, &"中".repeat(MAX_BUFFER_BYTES));
    assert!(output.len() <= MAX_BUFFER_BYTES);
    assert_eq!(output.len() + dropped, MAX_BUFFER_BYTES * 3);
}

#[tokio::test]
async fn pump_preserves_split_unicode_and_bounds_unterminated_output() {
    use tokio::io::AsyncWriteExt;
    let (mut writer, reader) = tokio::io::duplex(16384);
    let buffer = Arc::new(Mutex::new(OutputBuffer::default()));
    let (signal_tx, _signal_rx) = watch::channel(0u64);
    pump_stream(reader, buffer.clone(), signal_tx, true);
    writer.write_all(&[0xe4]).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    writer.write_all(&[0xb8, 0xad]).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(buffer.lock().stdout, "中");
    let large = vec![b'x'; MAX_BUFFER_BYTES + 8192];
    writer.write_all(&large).await.unwrap();
    writer.shutdown().await.unwrap();
    for _ in 0..100 {
        if buffer.lock().stdout_dropped > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let output = buffer.lock();
    assert!(output.stdout.len() <= MAX_BUFFER_BYTES);
    assert!(output.stdout_dropped > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_captures_stdout_and_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool
        .run(
            vec![
                "sh".into(),
                "-c".into(),
                "echo hello-shell; echo err-line >&2".into(),
            ],
            dir.path(),
            true,
        )
        .unwrap();
    let mut all_stdout = String::new();
    let mut all_stderr = String::new();
    let mut exit_code = None;
    for _ in 0..100 {
        let (delta, exited) = session.read_delta();
        all_stdout.push_str(&delta.stdout);
        all_stderr.push_str(&delta.stderr);
        if let Some(code) = delta.exit_code {
            exit_code = Some(code);
        }
        if exited {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(exit_code, Some(0));
    assert!(all_stdout.contains("hello-shell"), "{all_stdout}");
    assert!(all_stderr.contains("err-line"), "{all_stderr}");
    assert!(all_stdout.contains("[exit 0]"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_delta_returns_only_increment() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool
        .run(
            vec![
                "sh".into(),
                "-c".into(),
                "echo one; sleep 0.3; echo two".into(),
            ],
            dir.path(),
            true,
        )
        .unwrap();
    let mut first_stdout = String::new();
    for _ in 0..100 {
        let (delta, _) = session.read_delta();
        first_stdout.push_str(&delta.stdout);
        if first_stdout.contains("one") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(first_stdout.contains("one"), "{first_stdout}");
    let mut second_stdout = String::new();
    for _ in 0..100 {
        let (delta, _) = session.read_delta();
        second_stdout.push_str(&delta.stdout);
        if second_stdout.contains("two") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        !second_stdout.contains("one") && second_stdout.contains("two"),
        "增量应不含已读内容:{second_stdout}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kill_stops_running_process() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool
        .run(vec!["sleep".into(), "30".into()], dir.path(), true)
        .unwrap();
    assert!(session.kill().await, "活进程应可杀");
    assert!(!session.kill().await);
    let mut exit_code = None;
    for _ in 0..100 {
        let (delta, exited) = session.read_delta();
        if exited {
            exit_code = delta.exit_code;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(exit_code.is_some(), "终止后必须可观察到退出状态");
    assert!(pool.remove(&session.id).await);
}

#[cfg(unix)]
#[tokio::test]
async fn kill_terminates_background_children() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("child-finished");
    let command = format!("(sleep 1; touch '{}') & echo ready; wait", marker.display());
    let session = ShellSessions::default()
        .run(vec!["sh".into(), "-c".into(), command], dir.path(), true)
        .unwrap();
    let mut ready = false;
    for _ in 0..100 {
        if session.read_delta().0.stdout.contains("ready") {
            ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(ready, "后台子进程必须在终止前启动");
    assert!(session.kill().await);
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    assert!(!marker.exists(), "终止会话后后台子进程不应继续执行");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remove_kills_surviving_background_children_after_leader_exits() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("orphan-finished");
    let command = format!("(sleep 1; touch '{}') & echo spawned", marker.display());
    let pool = ShellSessions::default();
    let session = pool
        .run(vec!["sh".into(), "-c".into(), command], dir.path(), true)
        .unwrap();
    let mut exited = false;
    for _ in 0..80 {
        let (delta, done) = session.read_delta();
        let _ = delta;
        if done {
            exited = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(exited, "首进程应已退出并清空 child 句柄");
    assert_eq!(pool.remove_with_status(&session.id).await, Some(true));
    assert_eq!(pool.remove_with_status(&session.id).await, None);
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    assert!(
        !marker.exists(),
        "首进程退出后孤立的后台孙进程必须被 remove 杀死"
    );
}

#[tokio::test]
async fn empty_argv_returns_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let result = ShellSessions::default().run(Vec::new(), dir.path(), true);
    assert!(matches!(result, Err(e) if e.kind() == std::io::ErrorKind::InvalidInput));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdin_write_reaches_process() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool.run(vec!["cat".into()], dir.path(), true).unwrap();
    assert!(session.write_stdin("echo via-stdin\n").await.unwrap());
    for _ in 0..40 {
        let (delta, _) = session.read_delta();
        if delta.stdout.contains("via-stdin") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("stdin 内容未回显");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_utf8_output_does_not_break_pump() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool
        .run(
            vec![
                "sh".into(),
                "-c".into(),
                "printf 'bad\\377\\376 bytes\\n'; echo after-binary".into(),
            ],
            dir.path(),
            true,
        )
        .unwrap();
    let mut all_stdout = String::new();
    for _ in 0..60 {
        let (delta, exited) = session.read_delta();
        all_stdout.push_str(&delta.stdout);
        if exited && all_stdout.contains("after-binary") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("非 UTF-8 输出后 pump 应继续工作(累积:{all_stdout})");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wait_for_wakes_on_regex_pattern_then_exit() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::default();
    let session = pool
        .run(
            vec![
                "sh".into(),
                "-c".into(),
                "sleep 0.08; echo 'Listening on :8080'; sleep 0.12; echo 'bye'".into(),
            ],
            dir.path(),
            true,
        )
        .unwrap();
    let (delta, exited, matched, timed_out) = session
        .wait_for(Some("Listening on"), std::time::Duration::from_secs(5))
        .await
        .expect("regex match wait");
    assert!(!timed_out);
    assert!(matched);
    assert!(!exited, "命中就绪日志时进程仍在运行");
    assert!(delta.stdout.contains("Listening on :8080"));

    let (end_delta, exited2, _, timed_out2) = session
        .wait_for(None, std::time::Duration::from_secs(5))
        .await
        .expect("exit wait");
    assert!(!timed_out2);
    assert!(exited2);
    assert_eq!(end_delta.exit_code, Some(0));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drop_terminates_running_process_group_on_unix() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("leaked-on-drop");
    let cmd = format!("(sleep 1; touch '{}') & wait", marker.display());
    let session = ShellSession::spawn(
        "sh-drop-test".into(),
        vec!["sh".into(), "-c".into(), cmd],
        dir.path(),
        true,
    )
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    drop(session);
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    assert!(
        !marker.exists(),
        "Drop 必须终止整个进程组，防止孤儿进程写标记文件"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sessions_gc_exited_and_enforce_max_limit_and_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let pool = ShellSessions::with_max_sessions(2);

    let s1 = pool
        .run(
            vec!["sh".into(), "-c".into(), "echo a".into()],
            dir.path(),
            true,
        )
        .unwrap();
    let s2 = pool
        .run(
            vec!["sh".into(), "-c".into(), "echo b".into()],
            dir.path(),
            true,
        )
        .unwrap();
    s1.wait_for(None, std::time::Duration::from_secs(3))
        .await
        .unwrap();
    s2.wait_for(None, std::time::Duration::from_secs(3))
        .await
        .unwrap();

    let a1 = pool
        .run(vec!["sleep".into(), "30".into()], dir.path(), true)
        .unwrap();
    let a2 = pool
        .run(vec!["sleep".into(), "30".into()], dir.path(), true)
        .unwrap();
    let rejected = pool.run(vec!["sleep".into(), "30".into()], dir.path(), true);
    assert!(rejected.is_err(), "活跃会话满配额时不得无界扩张");

    drop(a1);
    drop(a2);
    pool.shutdown().await;
    assert!(pool.list().is_empty(), "shutdown 后会话池必须清空");
}
