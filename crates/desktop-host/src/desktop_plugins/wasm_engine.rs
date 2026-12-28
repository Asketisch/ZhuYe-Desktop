//! 桌面端 WASM 组件引擎单例、按需 Epoch 中断器、编译缓存与多 World 动态探测。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use wasmtime::component::{Component, Linker};
use wasmtime::{Config, Engine as WasmEngine};
use zhuye_wasm::{WasmTrustPolicy, sha256_hex, sidecar_path_for, verify_wasm_file_signature};

use super::host_dispatch::DesktopHostState;

/// Epoch 推进间隔（毫秒）。
pub(crate) const EPOCH_TICK_MS: u64 = 10;
const EPOCH_TICK: Duration = Duration::from_millis(EPOCH_TICK_MS);
const MAX_COMPONENT_CACHE: usize = 32;

pub(crate) mod wit_full {
    wasmtime::component::bindgen!({
        path: "src/desktop_plugins/wit",
        world: "zhuye:desktop/desktop-plugin@0.1.0",
    });
}

pub(crate) mod wit_mini {
    wasmtime::component::bindgen!({
        path: "src/desktop_plugins/wit",
        world: "zhuye:desktop/desktop-mini@0.1.0",
    });
}

pub(crate) mod wit_renderer {
    wasmtime::component::bindgen!({
        path: "src/desktop_plugins/wit",
        world: "zhuye:desktop/desktop-renderer@0.1.0",
    });
}

/// 进程级按需 Epoch ticker 状态（零活跃调用时挂起 Condvar，零后台空转唤醒）。
struct EpochTickerState {
    active_calls: Mutex<usize>,
    cv: Condvar,
}

static EPOCH_STATE: OnceLock<Arc<EpochTickerState>> = OnceLock::new();
static CACHE_HITS: AtomicU64 = AtomicU64::new(0);
static CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
static TOTAL_CALLS: AtomicU64 = AtomicU64::new(0);
static TOTAL_TRAPS: AtomicU64 = AtomicU64::new(0);

/// DevTools 可观测的桌面 WASM 运行时指标快照。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WasmDesktopMetrics {
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub cache_entries: usize,
    pub total_calls: u64,
    pub total_traps: u64,
}

/// 读取桌面 WASM 引擎编译缓存与调用/异常计数快照。
pub fn wasm_desktop_metrics() -> WasmDesktopMetrics {
    let entries = COMPONENT_CACHE
        .get()
        .and_then(|m| m.lock().ok())
        .map_or(0, |g| g.len());
    WasmDesktopMetrics {
        cache_hits: CACHE_HITS.load(Ordering::Relaxed),
        cache_misses: CACHE_MISSES.load(Ordering::Relaxed),
        cache_entries: entries,
        total_calls: TOTAL_CALLS.load(Ordering::Relaxed),
        total_traps: TOTAL_TRAPS.load(Ordering::Relaxed),
    }
}

pub(crate) fn record_call_metric(is_trap: bool) {
    TOTAL_CALLS.fetch_add(1, Ordering::Relaxed);
    if is_trap {
        TOTAL_TRAPS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Epoch 活跃守卫（RAII 计数，进入唤醒 ticker，退出减一）。
pub(crate) struct ActiveEpochGuard(&'static Arc<EpochTickerState>);

impl ActiveEpochGuard {
    pub(crate) fn enter() -> Self {
        let state = EPOCH_STATE.get_or_init(|| {
            Arc::new(EpochTickerState {
                active_calls: Mutex::new(0),
                cv: Condvar::new(),
            })
        });
        let mut active = state.active_calls.lock().unwrap_or_else(|e| e.into_inner());
        *active += 1;
        state.cv.notify_all();
        drop(active);
        Self(state)
    }
}

impl Drop for ActiveEpochGuard {
    fn drop(&mut self) {
        let mut active = self
            .0
            .active_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
    }
}

/// 获取桌面插件专用 Wasmtime 单例引擎（开启 Component Model 与 Epoch 中断），初始化失败返回错误。
pub(crate) fn desktop_engine() -> Result<&'static WasmEngine, String> {
    static ENGINE: OnceLock<Result<WasmEngine, String>> = OnceLock::new();
    let engine = ENGINE
        .get_or_init(|| {
            let mut cfg = Config::new();
            cfg.wasm_component_model(true);
            cfg.epoch_interruption(true);
            WasmEngine::new(&cfg).map_err(|e| format!("初始化桌面 WASM Engine 失败: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let state = EPOCH_STATE.get_or_init(|| {
        Arc::new(EpochTickerState {
            active_calls: Mutex::new(0),
            cv: Condvar::new(),
        })
    });
    static TICKER: OnceLock<Result<(), String>> = OnceLock::new();
    TICKER
        .get_or_init(|| {
            let state = Arc::clone(state);
            let engine_ref = engine.clone();
            std::thread::Builder::new()
                .name("zhuye-desktop-wasm-epoch".into())
                .spawn(move || {
                    loop {
                        {
                            let mut active =
                                state.active_calls.lock().unwrap_or_else(|e| e.into_inner());
                            while *active == 0 {
                                active = state.cv.wait(active).unwrap_or_else(|e| e.into_inner());
                            }
                        }
                        std::thread::sleep(EPOCH_TICK);
                        engine_ref.increment_epoch();
                    }
                })
                .map(|_| ())
                .map_err(|e| format!("启动桌面 WASM epoch 线程失败: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(engine)
}

static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);
static COMPONENT_CACHE: OnceLock<Mutex<HashMap<String, (u64, Component)>>> = OnceLock::new();

fn read_wasm_bounded(wasm_path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let limit = zhuye_plugin_api::MAX_WASM_FILE_BYTES;
    let file = std::fs::File::open(wasm_path)
        .map_err(|e| format!("打开 WASM 组件 {} 失败: {e}", wasm_path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取 WASM 组件 {} 失败: {e}", wasm_path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!(
            "WASM 文件超过体积上限（>{limit} 字节）: {}",
            wasm_path.display()
        ));
    }
    Ok(bytes)
}

fn verify_bytes_with_sidecar(
    wasm_path: &Path,
    bytes: &[u8],
    policy: &WasmTrustPolicy,
) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| format!("创建 WASM 验签临时目录失败: {e}"))?;
    let snap_wasm = dir.path().join("module.wasm");
    std::fs::write(&snap_wasm, bytes).map_err(|e| format!("写入验签快照失败: {e}"))?;
    let src_sidecar = sidecar_path_for(wasm_path);
    if src_sidecar.is_file() {
        let dst_sidecar = sidecar_path_for(&snap_wasm);
        std::fs::copy(&src_sidecar, &dst_sidecar)
            .map_err(|e| format!("复制 WASM 签名清单失败: {e}"))?;
    }
    verify_wasm_file_signature(&snap_wasm, policy).map_err(|e| format!("WASM 签名校验拒绝: {e}"))
}

/// 单次有界读取 `.wasm` 组件字节，以同一份字节完成验签与编译（消除 TOCTOU 与无界读入）。
pub(crate) fn load_verified_component(
    wasm_path: &Path,
    trusted_keys_hex: &[String],
    require_signature: bool,
) -> Result<(String, Component), String> {
    let bytes = read_wasm_bounded(wasm_path)?;
    if require_signature {
        verify_bytes_with_sidecar(
            wasm_path,
            &bytes,
            &WasmTrustPolicy::RequireSignature {
                trusted_public_keys_hex: trusted_keys_hex.to_vec(),
            },
        )?;
    } else if !trusted_keys_hex.is_empty() && sidecar_path_for(wasm_path).is_file() {
        verify_bytes_with_sidecar(
            wasm_path,
            &bytes,
            &WasmTrustPolicy::OptionalVerified {
                trusted_public_keys_hex: trusted_keys_hex.to_vec(),
            },
        )?;
    }

    let sha = sha256_hex(&bytes);
    let cache = COMPONENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock()
        && let Some((last_used, hit)) = guard.get_mut(&sha)
    {
        *last_used = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
        CACHE_HITS.fetch_add(1, Ordering::Relaxed);
        return Ok((sha, hit.clone()));
    }

    CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
    let engine = desktop_engine()?;
    let component =
        Component::from_binary(engine, &bytes).map_err(|e| format!("编译 WASM 组件失败: {e}"))?;
    if let Ok(mut guard) = cache.lock() {
        // 修复原因/依据：改用单调时钟真 LRU 淘汰，防止 HashMap 桶遍历随机逐出高频活跃插件组件。
        if !guard.contains_key(&sha)
            && guard.len() >= MAX_COMPONENT_CACHE
            && let Some(evict_key) = guard
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&evict_key);
        }
        let tick = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
        guard.insert(sha.clone(), (tick, component.clone()));
    }
    Ok((sha, component))
}

/// 探测 `.wasm` 组件实际导出的 `zhuye:desktop` 接口列表（供清单 `world = "auto"` 与 DevTools 使用）。
pub(crate) fn detect_exported_interfaces(component: &Component) -> Vec<String> {
    let candidates = [
        "zhuye:desktop/lifecycle@0.1.0",
        "zhuye:desktop/views@0.1.0",
        "zhuye:desktop/commands@0.1.0",
        "zhuye:desktop/providers@0.1.0",
    ];
    candidates
        .into_iter()
        .filter(|name| component.get_export_index(None, name).is_some())
        .map(str::to_string)
        .collect()
}

pub(crate) fn full_linker() -> Result<&'static Linker<DesktopHostState>, String> {
    static LINKER: OnceLock<Result<Linker<DesktopHostState>, String>> = OnceLock::new();
    LINKER
        .get_or_init(|| {
            let mut linker = Linker::new(desktop_engine()?);
            wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| e.to_string())?;
            wit_full::DesktopPlugin::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
                &mut linker,
                |s| s,
            )
            .map_err(|e| e.to_string())?;
            Ok(linker)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn mini_linker() -> Result<&'static Linker<DesktopHostState>, String> {
    static LINKER: OnceLock<Result<Linker<DesktopHostState>, String>> = OnceLock::new();
    LINKER
        .get_or_init(|| {
            let mut linker = Linker::new(desktop_engine()?);
            wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| e.to_string())?;
            wit_mini::DesktopMini::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
                &mut linker,
                |s| s,
            )
            .map_err(|e| e.to_string())?;
            Ok(linker)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn renderer_linker() -> Result<&'static Linker<DesktopHostState>, String> {
    static LINKER: OnceLock<Result<Linker<DesktopHostState>, String>> = OnceLock::new();
    LINKER
        .get_or_init(|| {
            let mut linker = Linker::new(desktop_engine()?);
            wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| e.to_string())?;
            wit_renderer::DesktopRenderer::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
                &mut linker,
                |s| s,
            )
            .map_err(|e| e.to_string())?;
            Ok(linker)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn deadline_ticks(timeout_ms: u64) -> u64 {
    (timeout_ms / EPOCH_TICK_MS).max(1)
}
