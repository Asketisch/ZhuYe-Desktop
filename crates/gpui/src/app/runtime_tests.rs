use super::*;
use zhuye_protocol::EventMsg;

#[test]
fn gpui_platform_sink_forwards_events_and_overwrites_browser_frame() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, mut rx) = unbounded::<ScopedSignal>();
    let (br_tx, mut br_rx) = unbounded::<BrowserSignal>();
    let latest_frames = Arc::new(Mutex::new(HashMap::new()));
    let frames_pending = Arc::new(AtomicBool::new(false));
    let latest = Arc::new(Mutex::new(None));
    let seq = Arc::new(AtomicU64::new(0));
    let sink = GpuiPlatformSink::new(
        rt.handle().clone(),
        tx,
        br_tx,
        latest_frames,
        frames_pending,
        latest.clone(),
        seq.clone(),
    );

    assert!(sink.prefers_binary_browser_frames());
    sink.emit_agent_event(Event::new("s1", EventMsg::ShutdownComplete));
    sink.emit_browser_frame("frame-1");
    sink.emit_browser_frame("frame-2");
    sink.emit_browser_state(BrowserWorkbenchSnapshot::default());

    assert_eq!(latest.lock().as_deref(), Some("frame-2"));
    assert_eq!(seq.load(Ordering::Acquire), 2);
    let got = rx.try_recv().unwrap();
    assert!(matches!(
        got,
        ScopedSignal::Event(scoped) if scoped.session_id.is_none() && scoped.event.id == "s1"
    ));
    assert!(matches!(br_rx.try_recv().unwrap(), BrowserSignal::State(_)));
}
