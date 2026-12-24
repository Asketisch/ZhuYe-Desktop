//! 烛夜嵌入式浏览器宿主（`desktop-host`）与 CEF Sidecar（`zhuye-browser-host`）
//! 之间的共享轻量化 IPC 协议与共享内存三缓冲帧环。

#![deny(missing_docs)]

#[cfg(target_os = "macos")]
pub mod mach_surface;
pub mod shm;
pub mod types;

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use types::{
    BrowserEngineKind, BrowserTabId, BrowserTabSnapshot, DownloadItem, LeaseStateDto,
    TabLifecycleState,
};

/// 长度前缀 IPC 单帧最大字节数（32 MiB，防止畸形长度触发 OOM）。
pub const MAX_IPC_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// 宿主与 Sidecar 间共享 IPC 协议版本（不匹配时拒绝附着以防二进制漂移）。
pub const IPC_PROTOCOL_VERSION: u32 = 1;

fn default_ipc_protocol_version() -> u32 {
    IPC_PROTOCOL_VERSION
}

/// 透传给 Sidecar 的输入事件（包含鼠标、滚轮、键盘、IME 组合与缩放手势）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BrowserInputPayload {
    /// 鼠标移动（归一化坐标 `0..1`）。
    MouseMove {
        /// 归一化 X。
        x: f64,
        /// 归一化 Y。
        y: f64,
        /// CDP 位掩码修饰键。
        modifiers: u32,
    },
    /// 鼠标按下。
    MouseDown {
        /// 归一化 X。
        x: f64,
        /// 归一化 Y。
        y: f64,
        /// 按键名（`left` / `middle` / `right`）。
        button: String,
        /// 连击次数。
        click_count: u32,
        /// CDP 位掩码修饰键。
        modifiers: u32,
    },
    /// 鼠标抬起。
    MouseUp {
        /// 归一化 X。
        x: f64,
        /// 归一化 Y。
        y: f64,
        /// 按键名。
        button: String,
        /// 连击次数。
        click_count: u32,
        /// CDP 位掩码修饰键。
        modifiers: u32,
    },
    /// 滚轮滚动。
    MouseWheel {
        /// 归一化 X。
        x: f64,
        /// 归一化 Y。
        y: f64,
        /// 水平增量（像素）。
        delta_x: f64,
        /// 垂直增量（像素）。
        delta_y: f64,
        /// CDP 位掩码修饰键。
        modifiers: u32,
    },
    /// 键盘按下或抬起。
    Key {
        /// `down` 或 `up`。
        action: String,
        /// Web `KeyboardEvent.key`。
        key: String,
        /// 键码标识。
        code: String,
        /// 可打印文本。
        text: Option<String>,
        /// Windows 虚拟键码。
        virtual_key_code: Option<u32>,
        /// CDP 位掩码修饰键。
        modifiers: u32,
    },
    /// 直接提交完整文本（非 ASCII / IME 确定文本）。
    InsertText {
        /// 要插入的文本。
        text: String,
    },
    /// IME 输入法组合串预览（未上屏）。
    ImeSetComposition {
        /// 组合中的拼音/文本。
        text: String,
        /// 选区光标起始偏移（UTF-16 字符单元）。
        cursor: usize,
    },
    /// 取消当前 IME 组合。
    ImeCancel,
    /// 双指捏合缩放手势。
    Pinch {
        /// 归一化中心 X。
        x: f64,
        /// 归一化中心 Y。
        y: f64,
        /// 相对缩放倍率。
        scale: f64,
    },
}

/// 帧传输方式句柄（由 Sidecar 随 `FrameReady` 返回）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FrameTransportHandle {
    /// macOS 跨进程 IOSurface Mach Send Port（接收端 `IOSurfaceLookupFromMachPort` 消费）。
    MacIoSurface {
        /// Mach port 编号。
        mach_port: u32,
    },
    /// 共享内存三缓冲槽位更新（对应 `ShmTripleBufferReader` 映射的文件）。
    ShmTripleBuffer {
        /// 共享内存文件路径。
        shm_path: String,
        /// 当前帧序列号。
        seq: u64,
    },
}

/// 宿主发送给 `zhuye-browser-host` Sidecar 的控制指令。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HostToSidecar {
    /// 新建受控标签页并开启 OSR 渲染与 DevTools 附着。
    CreateTab {
        /// 宿主分配的标签页 ID。
        tab_id: BrowserTabId,
        /// 初始 URL（默认 `about:blank`）。
        initial_url: Option<String>,
        /// 视口宽度（逻辑像素）。
        width: u32,
        /// 视口高度（逻辑像素）。
        height: u32,
        /// 高分屏缩放系数（如 `2.0`）。
        scale_factor: f32,
        /// 分配的 SHM 文件路径（用于跨平台/回退原始 BGRA 传输）。
        shm_path: Option<String>,
        /// macOS Mach IOSurface 通道标签页数值槽位（供零拷贝直推帧定位标签页）。
        #[serde(default)]
        tab_slot: Option<u32>,
    },
    /// 关闭标签页并回收渲染器。
    CloseTab {
        /// 目标标签页 ID。
        tab_id: BrowserTabId,
    },
    /// 切换可见性（`visible = false` 时停泊省电但保活页面与 CDP）。
    SetVisible {
        /// 目标标签页 ID。
        tab_id: BrowserTabId,
        /// 是否可见。
        visible: bool,
    },
    /// 调整标签页视口大小与 DPR。
    Resize {
        /// 目标标签页 ID。
        tab_id: BrowserTabId,
        /// 逻辑宽度。
        width: u32,
        /// 逻辑高度。
        height: u32,
        /// 缩放系数。
        scale_factor: f32,
    },
    /// 投递原生输入或 IME 事件。
    Input {
        /// 目标标签页 ID。
        tab_id: BrowserTabId,
        /// 输入事件载荷。
        payload: BrowserInputPayload,
    },
    /// 通过标签页内嵌 DevTools 通道发送 CDP 命令。
    CdpRequest {
        /// 目标标签页 ID。
        tab_id: BrowserTabId,
        /// 可选扁平目标会话 ID（用于 `Target.setAutoAttach(flatten: true)` 穿透跨域 iframe / OOPIF）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        /// 关联请求 ID。
        request_id: u64,
        /// CDP 方法名（如 `"Page.navigate"` / `"Accessibility.getFullAXTree"`）。
        method: String,
        /// CDP 参数对象。
        params: Value,
    },
    /// 更新受控下载目录。
    SetDownloadDir {
        /// 受控下载根目录绝对路径。
        dir: String,
    },
    /// 心跳探测。
    Ping {
        /// 探测序列号。
        seq: u64,
    },
    /// 优雅关闭 Sidecar 进程。
    Shutdown,
}

/// `zhuye-browser-host` Sidecar 回推给宿主的事件或应答。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SidecarToHost {
    /// Sidecar 启动就绪通知。
    Ready {
        /// Sidecar 声明的 IPC 协议版本（用于校验独立编译包兼容性）。
        #[serde(default = "default_ipc_protocol_version")]
        protocol_version: u32,
        /// CEF 引擎是否已激活（`false` 表示无可用 CEF 运行时，仅协议/桥接态）。
        cef_active: bool,
        /// 回环远程调试端口（用于写入 `DevToolsActivePort` 兼容旁路）。
        cdp_port: Option<u16>,
        /// 浏览器级 DevTools WS 路径。
        cdp_ws_path: Option<String>,
        /// CEF/Chromium 版本串。
        engine_version: Option<String>,
        /// 回传宿主通过环境变量下发的握手认证令牌（`ZHUYE_SIDECAR_TOKEN`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_token: Option<String>,
    },
    /// 标签页已生成一帧新画面。
    FrameReady {
        /// 来源标签页 ID。
        tab_id: BrowserTabId,
        /// 像素宽度。
        width: u32,
        /// 像素高度。
        height: u32,
        /// 缩放系数。
        scale_factor: f32,
        /// 传输句柄。
        transport: FrameTransportHandle,
    },
    /// 标签页导航/标题/加载状态变更。
    TabStateChanged {
        /// 标签页 ID。
        tab_id: BrowserTabId,
        /// 最新 URL。
        url: String,
        /// 最新标题。
        title: String,
        /// 是否可后退。
        can_go_back: bool,
        /// 是否可前进。
        can_go_forward: bool,
        /// 是否加载中。
        loading: bool,
    },
    /// CDP 命令响应回执。
    CdpResponse {
        /// 标签页 ID。
        tab_id: BrowserTabId,
        /// 对应请求 ID。
        request_id: u64,
        /// 成功结果（若成功）。
        result: Option<Value>,
        /// 错误消息（若失败）。
        error: Option<String>,
    },
    /// 异步 CDP 事件广播（如 `Page.frameNavigated`、`Runtime.consoleAPICalled`）。
    CdpEvent {
        /// 标签页 ID。
        tab_id: BrowserTabId,
        /// 若事件来自跨域子帧（OOPIF），此处携带其扁平 `sessionId`。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        /// CDP 事件方法名。
        method: String,
        /// CDP 事件参数。
        params: Value,
    },
    /// 页面内 IME 光标矩形变更（逻辑像素，用于定位系统输入法候选框）。
    ImeBoundsChanged {
        /// 标签页 ID。
        tab_id: BrowserTabId,
        /// 光标 X。
        x: f32,
        /// 光标 Y。
        y: f32,
        /// 光标宽度。
        width: f32,
        /// 光标高度。
        height: f32,
    },
    /// 下载状态更新。
    DownloadUpdated {
        /// 下载条目。
        item: DownloadItem,
    },
    /// 页面请求打开文件选择器（受控上传保护门控）。
    FileChooserRequested {
        /// 标签页 ID。
        tab_id: BrowserTabId,
        /// 请求模式（`open` / `open_multiple` / `save`）。
        mode: String,
        /// 接受的 MIME/扩展名过滤。
        accept_filters: Vec<String>,
    },
    /// 心跳回复。
    Pong {
        /// 探测序列号。
        seq: u64,
    },
    /// Sidecar 内部结构化错误通知。
    Error {
        /// 关联标签页 ID（若有）。
        tab_id: Option<BrowserTabId>,
        /// 错误详情。
        message: String,
    },
}

/// 常量时间字节切片比对：先经 SHA-256 映射为固定 32 字节摘要，消除长度相关的计时侧信道。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let mut diff = 0u8;
    for (&x, &y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 将任意可序列化 IPC 消息编码为「4 字节小端长度 + JSON 载荷」。
pub fn encode_ipc_message<T: Serialize>(msg: &T) -> std::io::Result<Vec<u8>> {
    let payload = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("IPC 帧超限: {} bytes", payload.len()),
        ));
    }
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// 同步写入一条带长度前缀的 IPC 消息并 flush。
pub fn write_ipc_message<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> std::io::Result<()> {
    let frame = encode_ipc_message(msg)?;
    writer.write_all(&frame)?;
    writer.flush()
}

/// 从同步流读取并反序列化一条带长度前缀的 IPC 消息。
pub fn read_ipc_message<R: Read, T: for<'de> Deserialize<'de>>(
    reader: &mut R,
) -> std::io::Result<T> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("非法 IPC 帧长度: {len}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    serde_json::from_slice(&buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn ipc_roundtrip_host_and_sidecar_messages() {
        let req = HostToSidecar::CreateTab {
            tab_id: BrowserTabId::new("tab-1"),
            initial_url: Some("http://localhost:3000".into()),
            width: 1280,
            height: 800,
            scale_factor: 2.0,
            shm_path: Some("/tmp/tab-1.shm".into()),
            tab_slot: Some(1),
        };
        let encoded = encode_ipc_message(&req).unwrap();
        let mut cursor = Cursor::new(encoded);
        let decoded: HostToSidecar = read_ipc_message(&mut cursor).unwrap();
        assert!(matches!(
            decoded,
            HostToSidecar::CreateTab {
                width: 1280,
                height: 800,
                ..
            }
        ));

        let ev = SidecarToHost::FrameReady {
            tab_id: BrowserTabId::new("tab-1"),
            width: 2560,
            height: 1600,
            scale_factor: 2.0,
            transport: FrameTransportHandle::MacIoSurface { mach_port: 42 },
        };
        let mut buf = Vec::new();
        write_ipc_message(&mut buf, &ev).unwrap();
        let decoded_ev: SidecarToHost = read_ipc_message(&mut Cursor::new(buf)).unwrap();
        assert!(matches!(
            decoded_ev,
            SidecarToHost::FrameReady {
                width: 2560,
                height: 1600,
                ..
            }
        ));

        let cdp_req = HostToSidecar::CdpRequest {
            tab_id: BrowserTabId::new("tab-1"),
            session_id: Some("oopif-sess-1".into()),
            request_id: 7,
            method: "Runtime.evaluate".into(),
            params: serde_json::json!({"expression": "1+1"}),
        };
        let encoded_cdp = encode_ipc_message(&cdp_req).unwrap();
        let decoded_cdp: HostToSidecar = read_ipc_message(&mut Cursor::new(encoded_cdp)).unwrap();
        assert!(matches!(
            decoded_cdp,
            HostToSidecar::CdpRequest {
                session_id: Some(ref s),
                ..
            } if s == "oopif-sess-1"
        ));
    }

    #[test]
    fn read_ipc_message_rejects_oversized_frame() {
        let bad_len = (MAX_IPC_FRAME_BYTES as u32 + 1).to_le_bytes();
        let err = read_ipc_message::<_, HostToSidecar>(&mut Cursor::new(bad_len)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
