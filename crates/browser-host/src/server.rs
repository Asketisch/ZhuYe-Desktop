//! Sidecar 回环 TCP 控制客户端与长度前缀帧事件循环。

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use zhuye_browser_ipc::{HostToSidecar, MAX_IPC_FRAME_BYTES, encode_ipc_message};

use crate::cef_loader::probe_cef_library;
use crate::session::SidecarSession;

/// 连接与运行参数。
pub struct SidecarConfig {
    /// 宿主监听地址（`127.0.0.1:<port>`）。
    pub connect_addr: String,
    /// CEF 运行时目录（用于探针与初始化校验）。
    pub cef_dir: Option<std::path::PathBuf>,
    /// 持久化浏览器 Profile 根目录（用于 Cookie/Cache 与写入 `DevToolsActivePort`）。
    pub profile_dir: Option<std::path::PathBuf>,
    /// 启用测试图案渲染（SHM BGRA8 直写验证，无需完整 CEF 窗口回调）。
    pub test_pattern: bool,
    /// macOS 零拷贝 `IOSurface` Mach Bootstrap 服务名（通常通过环境变量或 `--surf-service` 传入）。
    pub surf_service: Option<String>,
}

/// 连接到宿主监听地址并驱动长度前缀 JSON 指令循环，直到收到 `Shutdown` 或通道断开。
pub async fn run_sidecar_client(cfg: SidecarConfig) -> Result<(), String> {
    let mut stream = TcpStream::connect(&cfg.connect_addr)
        .await
        .map_err(|e| format!("连接宿主控制通道 {} 失败: {e}", cfg.connect_addr))?;

    let probe = cfg
        .cef_dir
        .as_deref()
        .and_then(|dir| probe_cef_library(dir).ok());
    let engine_version = probe
        .as_ref()
        .and_then(|p| p.major_version.map(|v| format!("cef-{v}")))
        .or_else(|| cfg.test_pattern.then(|| "test-pattern".to_string()));

    // 未启用 cef-osr 特性时，仅显式测试图案模式声明 cef_active=true，其余情况平滑回退 Chrome CDP。
    let cef_active = cfg.test_pattern;
    let mut session = SidecarSession::new(cef_active, cfg.test_pattern);

    let ready_bytes = encode_ipc_message(&session.ready_event(engine_version))
        .map_err(|e| format!("编码 Ready 消息失败: {e}"))?;
    stream
        .write_all(&ready_bytes)
        .await
        .map_err(|e| format!("发送 Ready 消息失败: {e}"))?;

    loop {
        let payload = match read_frame(&mut stream).await {
            Ok(p) => p,
            Err(_) => break,
        };
        let Ok(cmd) = serde_json::from_slice::<HostToSidecar>(&payload) else {
            continue;
        };
        let (responses, should_exit) = session.handle_command(cmd);
        for ev in responses {
            if let Ok(bytes) = encode_ipc_message(&ev)
                && stream.write_all(&bytes).await.is_err()
            {
                return Ok(());
            }
        }
        if should_exit {
            break;
        }
    }
    Ok(())
}

async fn read_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> std::io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("非法 IPC 帧长度: {len}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(buf)
}
