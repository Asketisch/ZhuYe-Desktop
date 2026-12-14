//! `browser-host` Sidecar 集成测试：验证 TCP IPC 建连、`ShmTripleBuffer` 像素传输与 CDP 路由。

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zhuye_browser_host::server::{SidecarConfig, run_sidecar_client};
use zhuye_browser_ipc::shm::{DEFAULT_SLOT_CAPACITY, ShmTripleBufferReader, ShmTripleBufferWriter};
use zhuye_browser_ipc::{
    BrowserTabId, FrameTransportHandle, HostToSidecar, MAX_IPC_FRAME_BYTES, SidecarToHost,
    encode_ipc_message,
};

async fn read_ipc(stream: &mut tokio::net::TcpStream) -> SidecarToHost {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await.unwrap();
    let len = u32::from_le_bytes(len_buf) as usize;
    assert!(len > 0 && len <= MAX_IPC_FRAME_BYTES);
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await.unwrap();
    serde_json::from_slice(&buf).unwrap()
}

#[tokio::test]
async fn sidecar_streams_shm_frames_and_replies_to_cdp_and_shutdown() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(run_sidecar_client(SidecarConfig {
        connect_addr: addr.to_string(),
        cef_dir: None,
        profile_dir: None,
        test_pattern: true,
        surf_service: None,
    }));

    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();

    let ready = read_ipc(&mut stream).await;
    assert!(matches!(
        ready,
        SidecarToHost::Ready {
            cef_active: true,
            ..
        }
    ));

    let shm_file =
        std::env::temp_dir().join(format!("zhuye-sidecar-it-{}.shm", std::process::id()));
    let _writer = ShmTripleBufferWriter::create(&shm_file, DEFAULT_SLOT_CAPACITY).unwrap();
    let reader = ShmTripleBufferReader::open(&shm_file).unwrap();

    let create = HostToSidecar::CreateTab {
        tab_id: BrowserTabId::new("tab-it-1"),
        initial_url: Some("https://example.test".into()),
        width: 160,
        height: 90,
        scale_factor: 1.0,
        shm_path: Some(shm_file.to_string_lossy().into_owned()),
        tab_slot: None,
    };
    stream
        .write_all(&encode_ipc_message(&create).unwrap())
        .await
        .unwrap();

    let ev1 = read_ipc(&mut stream).await;
    assert!(matches!(ev1, SidecarToHost::TabStateChanged { .. }));
    let ev2 = read_ipc(&mut stream).await;
    let SidecarToHost::FrameReady {
        width,
        height,
        transport: FrameTransportHandle::ShmTripleBuffer { seq, .. },
        ..
    } = ev2
    else {
        panic!("应收到 ShmTripleBuffer FrameReady，实际: {ev2:?}");
    };
    assert_eq!((width, height, seq), (160, 90, 1));
    let frame = reader.read_if_newer(0).expect("SHM 应包含有效写入帧");
    assert_eq!(frame.bgra.len(), 160 * 90 * 4);

    let cdp = HostToSidecar::CdpRequest {
        tab_id: BrowserTabId::new("tab-it-1"),
        session_id: None,
        request_id: 7,
        method: "Runtime.evaluate".into(),
        params: serde_json::json!({"expression": "window.location.href"}),
    };
    stream
        .write_all(&encode_ipc_message(&cdp).unwrap())
        .await
        .unwrap();
    let ev3 = read_ipc(&mut stream).await;
    assert!(matches!(
        ev3,
        SidecarToHost::CdpResponse {
            request_id: 7,
            result: Some(_),
            error: None,
            ..
        }
    ));

    stream
        .write_all(&encode_ipc_message(&HostToSidecar::Shutdown).unwrap())
        .await
        .unwrap();
    server_task.await.unwrap().unwrap();
    let _ = std::fs::remove_file(&shm_file);
}
