//! macOS 零拷贝 GPU `IOSurface` 转换与 Mach 发送器。
//!
//! Chromium OSR 的 `on_accelerated_paint` 通过 `shared_texture_io_surface` 交付由内部复用池
//! 管理的 `BGRA8`/`RGBA8` 纹理句柄（回调返回后即被 Chromium 回收，见 CEF 文档）。
//! 本模块在 GPU 侧用轻量 Metal Compute Shader 将其转为 Sidecar 自有 3 槽循环池中的
//! `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange` (`'420f'`) 双平面 `IOSurface`
//! （与 GPUI `surface_fragment` BT.601 Full-Range 着色器精确匹配），随后直接经 Mach
//! Bootstrap 通道零拷贝发送给宿主。

#![cfg(all(target_os = "macos", feature = "cef-osr"))]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType};
use objc2_foundation::NSString;
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceAllocSize, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfacePlaneBytesPerElement, kIOSurfacePlaneBytesPerRow, kIOSurfacePlaneHeight,
    kIOSurfacePlaneInfo, kIOSurfacePlaneOffset, kIOSurfacePlaneSize, kIOSurfacePlaneWidth,
    kIOSurfaceWidth,
};
use objc2_metal::{
    MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary, MTLPixelFormat,
    MTLSize, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use std::sync::Mutex;
use zhuye_browser_ipc::mach_surface::MachSurfaceSender;

/// `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange` (`'420f'`)。
const PIXEL_FORMAT_420F: u32 = u32::from_be_bytes(*b"420f");
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const PIXEL_FORMAT_RGBA: u32 = u32::from_be_bytes(*b"RGBA");
const RING_SLOTS: usize = 3;

const CONVERT_SHADER_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;

inline float3 rgb_to_ycbcr_601_full(float3 rgb) {
    float y  =  0.299000f * rgb.r + 0.587000f * rgb.g + 0.114000f * rgb.b;
    float cb = -0.168736f * rgb.r - 0.331264f * rgb.g + 0.500000f * rgb.b + 0.5f;
    float cr =  0.500000f * rgb.r - 0.418688f * rgb.g - 0.081312f * rgb.b + 0.5f;
    return clamp(float3(y, cb, cr), 0.0f, 1.0f);
}

kernel void rgb_to_420f(
    texture2d<float, access::read>  src    [[texture(0)]],
    texture2d<float, access::write> dst_y  [[texture(1)]],
    texture2d<float, access::write> dst_uv [[texture(2)]],
    uint2 tid [[thread_position_in_grid]])
{
    uint cw = dst_uv.get_width();
    uint ch = dst_uv.get_height();
    if (tid.x >= cw || tid.y >= ch) {
        return;
    }

    uint w = dst_y.get_width();
    uint h = dst_y.get_height();
    uint x0 = tid.x * 2u;
    uint y0 = tid.y * 2u;
    uint x1 = min(x0 + 1u, w - 1u);
    uint y1 = min(y0 + 1u, h - 1u);

    float3 c00 = src.read(uint2(x0, y0)).rgb;
    float3 c10 = src.read(uint2(x1, y0)).rgb;
    float3 c01 = src.read(uint2(x0, y1)).rgb;
    float3 c11 = src.read(uint2(x1, y1)).rgb;

    dst_y.write(float4(rgb_to_ycbcr_601_full(c00).x, 0.0f, 0.0f, 1.0f), uint2(x0, y0));
    if (x0 + 1u < w) {
        dst_y.write(float4(rgb_to_ycbcr_601_full(c10).x, 0.0f, 0.0f, 1.0f), uint2(x1, y0));
    }
    if (y0 + 1u < h) {
        dst_y.write(float4(rgb_to_ycbcr_601_full(c01).x, 0.0f, 0.0f, 1.0f), uint2(x0, y1));
    }
    if (x0 + 1u < w && y0 + 1u < h) {
        dst_y.write(float4(rgb_to_ycbcr_601_full(c11).x, 0.0f, 0.0f, 1.0f), uint2(x1, y1));
    }

    float3 avg = 0.25f * (c00 + c10 + c01 + c11);
    float3 yuv_avg = rgb_to_ycbcr_601_full(avg);
    dst_uv.write(float4(yuv_avg.y, yuv_avg.z, 0.0f, 1.0f), tid);
}
"#;

struct SurfaceSlot {
    surface: objc2_core_foundation::CFRetained<IOSurfaceRef>,
    tex_y: Retained<ProtocolObject<dyn MTLTexture>>,
    tex_uv: Retained<ProtocolObject<dyn MTLTexture>>,
}

struct TabSurfacePool {
    width: u32,
    height: u32,
    next_idx: usize,
    slots: Vec<SurfaceSlot>,
}

struct MetalConverter {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    pools: HashMap<u32, TabSurfacePool>,
}

// Metal Device / CommandQueue / ComputePipelineState 是 Apple 官方保证的线程安全对象；
// `pools` 仅由 `MachSurfaceClient::converter` 内部的 `Mutex` 独占串行访问。
unsafe impl Send for MetalConverter {}
unsafe impl Sync for MetalConverter {}

/// CEF Sidecar 侧 macOS 零拷贝 `IOSurface` 发布客户端。
pub struct MachSurfaceClient {
    sender: MachSurfaceSender,
    converter: Mutex<MetalConverter>,
    seq: AtomicU64,
}

impl MachSurfaceClient {
    /// 从启动环境与参数初始化 Metal 转换管线及 Mach 发送端；受限环境返回 `None` 以便回退 SHM。
    pub fn from_env(surf_service: Option<&str>) -> Option<Self> {
        let service = surf_service
            .map(str::to_string)
            .or_else(|| std::env::var("ZHUYE_SURF_SERVICE").ok())?;
        if service.trim().is_empty() {
            return None;
        }
        let cookie_hex = std::env::var("ZHUYE_SURF_COOKIE").ok()?;
        let cookie = u64::from_str_radix(cookie_hex.trim(), 16).ok()?;
        match Self::connect_with(&service, cookie) {
            Ok(client) => Some(client),
            Err(err) => {
                eprintln!("[zhuye-browser-host] Mach IOSurface 通道初始化失败，回退 SHM: {err}");
                None
            }
        }
    }

    /// 连接指定 Mach Bootstrap 服务并编译 Metal 色彩空间转换核。
    pub fn connect_with(service: &str, cookie: u64) -> Result<Self, String> {
        let sender = MachSurfaceSender::connect(service, cookie)?;
        let converter = MetalConverter::new()?;
        Ok(Self {
            sender,
            converter: Mutex::new(converter),
            seq: AtomicU64::new(1),
        })
    }

    /// 释放指定标签槽位持有的循环池资源。
    pub fn remove_tab_slot(&self, tab_slot: u32) {
        self.converter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pools
            .remove(&tab_slot);
    }

    /// 在 GPU 上将 Chromium 共享 `IOSurface` 转为自有 `'420f'` 平面帧并零拷贝发送 Mach Port。
    ///
    /// 返回 `Ok(true)` 表示已通过零拷贝送达宿主；返回 `Ok(false)` 表示源格式不受支持需走 SHM 回退。
    pub fn publish_io_surface(
        &self,
        tab_slot: u32,
        src_surface_ptr: *mut c_void,
        fallback_width: u32,
        fallback_height: u32,
        scale_factor: f32,
    ) -> Result<bool, String> {
        if src_surface_ptr.is_null() {
            return Ok(false);
        }
        // `on_accelerated_paint` 传入的是有效但无所有权的 IOSurfaceRef 裸指针，仅在当前回调内有效。
        let src_surface: &IOSurfaceRef = unsafe { &*(src_surface_ptr.cast::<IOSurfaceRef>()) };
        let w = u32::try_from(src_surface.width()).unwrap_or(0);
        let h = u32::try_from(src_surface.height()).unwrap_or(0);
        let width = if w > 0 { w } else { fallback_width.max(1) };
        let height = if h > 0 { h } else { fallback_height.max(1) };

        let src_fmt = match src_surface.pixel_format() {
            PIXEL_FORMAT_BGRA | 0 => MTLPixelFormat::BGRA8Unorm,
            PIXEL_FORMAT_RGBA => MTLPixelFormat::RGBA8Unorm,
            other => {
                let _ = other;
                return Ok(false);
            }
        };

        let port = {
            let mut conv = self.converter.lock().unwrap_or_else(|e| e.into_inner());
            conv.convert_to_420f_port(tab_slot, src_surface, src_fmt, width, height)?
        };
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        self.sender
            .send_surface_port(tab_slot, port, width, height, scale_factor, seq)?;
        Ok(true)
    }
}

impl MetalConverter {
    fn new() -> Result<Self, String> {
        let device =
            MTLCreateSystemDefaultDevice().ok_or_else(|| "无可用系统 Metal 设备".to_string())?;
        let queue = device
            .newCommandQueue()
            .ok_or_else(|| "创建 Metal CommandQueue 失败".to_string())?;
        let source = NSString::from_str(CONVERT_SHADER_MSL);
        let library = device
            .newLibraryWithSource_options_error(&source, None)
            .map_err(|e| format!("编译 Metal rgb_to_420f Shader 失败: {e:?}"))?;
        let fn_name = NSString::from_str("rgb_to_420f");
        let function = library
            .newFunctionWithName(&fn_name)
            .ok_or_else(|| "Metal 库中缺少 rgb_to_420f 核函数".to_string())?;
        let pipeline = device
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|e| format!("创建 Metal ComputePipeline 失败: {e:?}"))?;
        Ok(Self {
            device,
            queue,
            pipeline,
            pools: HashMap::new(),
        })
    }

    fn convert_to_420f_port(
        &mut self,
        tab_slot: u32,
        src_surface: &IOSurfaceRef,
        src_fmt: MTLPixelFormat,
        width: u32,
        height: u32,
    ) -> Result<u32, String> {
        let src_desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                src_fmt,
                width as usize,
                height as usize,
                false,
            )
        };
        src_desc.setUsage(MTLTextureUsage::ShaderRead);
        let src_tex = self
            .device
            .newTextureWithDescriptor_iosurface_plane(&src_desc, src_surface, 0)
            .ok_or_else(|| "包装源 IOSurface 为 Metal 纹理失败".to_string())?;

        let needs_rebuild = match self.pools.get(&tab_slot) {
            Some(pool) => pool.width != width || pool.height != height || pool.slots.is_empty(),
            None => true,
        };
        if needs_rebuild {
            let mut slots = Vec::with_capacity(RING_SLOTS);
            for _ in 0..RING_SLOTS {
                slots.push(create_420f_slot(&self.device, width, height)?);
            }
            self.pools.insert(
                tab_slot,
                TabSurfacePool {
                    width,
                    height,
                    next_idx: 0,
                    slots,
                },
            );
        }

        let pool = self
            .pools
            .get_mut(&tab_slot)
            .ok_or_else(|| "IOSurface 循环池缺失".to_string())?;
        let idx = pool.next_idx;
        pool.next_idx = (pool.next_idx + 1) % pool.slots.len();
        let slot = &pool.slots[idx];

        let cmd = self
            .queue
            .commandBuffer()
            .ok_or_else(|| "分配 Metal CommandBuffer 失败".to_string())?;
        let enc = cmd
            .computeCommandEncoder()
            .ok_or_else(|| "创建 Metal ComputeCommandEncoder 失败".to_string())?;
        enc.setComputePipelineState(&self.pipeline);
        unsafe {
            enc.setTexture_atIndex(Some(&src_tex), 0);
            enc.setTexture_atIndex(Some(&slot.tex_y), 1);
            enc.setTexture_atIndex(Some(&slot.tex_uv), 2);
        }
        let cw = (width as usize).div_ceil(2);
        let ch = (height as usize).div_ceil(2);
        enc.dispatchThreads_threadsPerThreadgroup(
            MTLSize {
                width: cw,
                height: ch,
                depth: 1,
            },
            MTLSize {
                width: 16,
                height: 16,
                depth: 1,
            },
        );
        enc.endEncoding();
        cmd.commit();
        // 等待 GPU 计算写回统一内存完成后再递交 Mach Port，确保宿主端采样无撕裂且与 Chromium 池彻底解耦。
        cmd.waitUntilCompleted();

        let port = slot.surface.create_mach_port();
        if port == 0 {
            return Err("IOSurfaceCreateMachPort 返回空句柄".to_string());
        }
        Ok(port)
    }
}

fn align_up_checked(v: usize, align: usize) -> Result<usize, String> {
    v.checked_add(align - 1)
        .map(|x| x & !(align - 1))
        .ok_or_else(|| "IOSurface 对齐计算溢出".to_string())
}

fn to_cf_i32(v: usize, label: &str) -> Result<i32, String> {
    i32::try_from(v).map_err(|_| format!("IOSurface {label} 超出 i32 范围: {v}"))
}

fn create_420f_slot(
    device: &ProtocolObject<dyn MTLDevice>,
    width: u32,
    height: u32,
) -> Result<SurfaceSlot, String> {
    if width == 0 || height == 0 {
        return Err("IOSurface 尺寸必须大于 0".to_string());
    }
    let w = width as usize;
    let h = height as usize;
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);

    let bpr0 = align_up_checked(w, 64)?;
    let size0 = bpr0
        .checked_mul(h)
        .ok_or_else(|| "IOSurface Y 平面字节数溢出".to_string())?;
    let off1 = align_up_checked(size0, 4096)?;
    let cw2 = cw
        .checked_mul(2)
        .ok_or_else(|| "IOSurface CbCr 行宽溢出".to_string())?;
    let bpr1 = align_up_checked(cw2, 64)?;
    let size1 = bpr1
        .checked_mul(ch)
        .ok_or_else(|| "IOSurface CbCr 平面字节数溢出".to_string())?;
    let alloc_size = off1
        .checked_add(size1)
        .ok_or_else(|| "IOSurface 总字节数溢出".to_string())?;
    let (w_i32, h_i32, bpr0_i32, size0_i32) = (
        to_cf_i32(w, "width")?,
        to_cf_i32(h, "height")?,
        to_cf_i32(bpr0, "bpr0")?,
        to_cf_i32(size0, "size0")?,
    );
    let (cw_i32, ch_i32, bpr1_i32, off1_i32, size1_i32) = (
        to_cf_i32(cw, "cw")?,
        to_cf_i32(ch, "ch")?,
        to_cf_i32(bpr1, "bpr1")?,
        to_cf_i32(off1, "off1")?,
        to_cf_i32(size1, "size1")?,
    );
    let alloc_isize = isize::try_from(alloc_size)
        .map_err(|_| format!("IOSurface alloc_size 超出 isize 范围: {alloc_size}"))?;

    let surface = unsafe {
        let p0_w = CFNumber::new_i32(w_i32);
        let p0_h = CFNumber::new_i32(h_i32);
        let p0_bpr = CFNumber::new_i32(bpr0_i32);
        let p0_bpe = CFNumber::new_i32(1);
        let p0_off = CFNumber::new_i32(0);
        let p0_sz = CFNumber::new_i32(size0_i32);
        let p0_keys: [&CFString; 6] = [
            kIOSurfacePlaneWidth,
            kIOSurfacePlaneHeight,
            kIOSurfacePlaneBytesPerRow,
            kIOSurfacePlaneBytesPerElement,
            kIOSurfacePlaneOffset,
            kIOSurfacePlaneSize,
        ];
        let p0_vals: [&CFType; 6] = [
            p0_w.as_ref(),
            p0_h.as_ref(),
            p0_bpr.as_ref(),
            p0_bpe.as_ref(),
            p0_off.as_ref(),
            p0_sz.as_ref(),
        ];
        let plane0 = CFDictionary::from_slices(&p0_keys, &p0_vals);

        let p1_w = CFNumber::new_i32(cw_i32);
        let p1_h = CFNumber::new_i32(ch_i32);
        let p1_bpr = CFNumber::new_i32(bpr1_i32);
        let p1_bpe = CFNumber::new_i32(2);
        let p1_off = CFNumber::new_i32(off1_i32);
        let p1_sz = CFNumber::new_i32(size1_i32);
        let p1_keys: [&CFString; 6] = [
            kIOSurfacePlaneWidth,
            kIOSurfacePlaneHeight,
            kIOSurfacePlaneBytesPerRow,
            kIOSurfacePlaneBytesPerElement,
            kIOSurfacePlaneOffset,
            kIOSurfacePlaneSize,
        ];
        let p1_vals: [&CFType; 6] = [
            p1_w.as_ref(),
            p1_h.as_ref(),
            p1_bpr.as_ref(),
            p1_bpe.as_ref(),
            p1_off.as_ref(),
            p1_sz.as_ref(),
        ];
        let plane1 = CFDictionary::from_slices(&p1_keys, &p1_vals);

        let planes = CFArray::<CFType>::from_objects(&[plane0.as_ref(), plane1.as_ref()]);
        let surf_w = CFNumber::new_i32(w_i32);
        let surf_h = CFNumber::new_i32(h_i32);
        let surf_fmt = CFNumber::new_i32(PIXEL_FORMAT_420F as i32);
        let surf_sz = CFNumber::new_isize(alloc_isize);
        let top_keys: [&CFString; 5] = [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfacePixelFormat,
            kIOSurfaceAllocSize,
            kIOSurfacePlaneInfo,
        ];
        let top_vals: [&CFType; 5] = [
            surf_w.as_ref(),
            surf_h.as_ref(),
            surf_fmt.as_ref(),
            surf_sz.as_ref(),
            planes.as_ref(),
        ];
        let props = CFDictionary::from_slices(&top_keys, &top_vals);
        IOSurfaceRef::new(props.as_opaque())
            .ok_or_else(|| format!("IOSurfaceCreate(420f {width}x{height}) 失败"))?
    };

    let y_desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::R8Unorm,
            w,
            h,
            false,
        )
    };
    y_desc.setUsage(MTLTextureUsage::ShaderWrite);
    let tex_y = device
        .newTextureWithDescriptor_iosurface_plane(&y_desc, &surface, 0)
        .ok_or_else(|| "绑定 420f Y 平面 Metal 纹理失败".to_string())?;

    let uv_desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RG8Unorm,
            cw,
            ch,
            false,
        )
    };
    uv_desc.setUsage(MTLTextureUsage::ShaderWrite);
    let tex_uv = device
        .newTextureWithDescriptor_iosurface_plane(&uv_desc, &surface, 1)
        .ok_or_else(|| "绑定 420f CbCr 平面 Metal 纹理失败".to_string())?;

    Ok(SurfaceSlot {
        surface,
        tex_y,
        tex_uv,
    })
}

#[cfg(test)]
#[path = "mach_surface_tests.rs"]
mod tests;
