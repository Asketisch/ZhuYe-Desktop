//! macOS 跨进程零拷贝像素通道：`IOSurface` Mach Port -> `CVPixelBuffer`（供 `gpui_kit::surface` 直接合成）。

#[cfg(target_os = "macos")]
use std::ptr::{NonNull, null_mut};

#[cfg(target_os = "macos")]
use objc2_core_foundation::CFRetained;
#[cfg(target_os = "macos")]
use objc2_core_video::{CVPixelBuffer, CVPixelBufferCreateWithIOSurface, kCVReturnSuccess};
#[cfg(target_os = "macos")]
use objc2_io_surface::IOSurfaceRef;

/// 从跨进程传来的 `IOSurface` Mach Send Port 查找表面并零拷贝封装为 `CVPixelBuffer`。
#[cfg(target_os = "macos")]
pub fn cv_pixel_buffer_from_mach_port(mach_port: u32) -> Option<CFRetained<CVPixelBuffer>> {
    if mach_port == 0 {
        return None;
    }
    let surface = IOSurfaceRef::lookup_from_mach_port(mach_port)?;
    cv_pixel_buffer_from_iosurface(&surface)
}

/// 将任意已持有的 `IOSurfaceRef` 零拷贝封装为 `CVPixelBuffer`。
#[cfg(target_os = "macos")]
pub fn cv_pixel_buffer_from_iosurface(surface: &IOSurfaceRef) -> Option<CFRetained<CVPixelBuffer>> {
    let mut out: *mut CVPixelBuffer = null_mut();
    let out_ptr = NonNull::from(&mut out);
    // Safety: `surface` 为合法的 CFRetained 引用，`out_ptr` 指向栈上有效 `*mut CVPixelBuffer`。
    let rc = unsafe { CVPixelBufferCreateWithIOSurface(None, surface, None, out_ptr) };
    if rc != kCVReturnSuccess {
        return None;
    }
    let non_null = NonNull::new(out)?;
    // Safety: CoreVideo 返回 `kCVReturnSuccess` 且指针非空，调用方接管初始 +1 引用计数。
    Some(unsafe { CFRetained::from_raw(non_null) })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetHeight, CVPixelBufferGetIOSurface,
        CVPixelBufferGetWidth, kCVPixelFormatType_32BGRA,
    };

    use super::*;

    #[test]
    fn iosurface_mach_port_roundtrips_to_cv_pixel_buffer() {
        use objc2_core_foundation::{CFDictionary, CFString, CFType};
        use objc2_core_video::kCVPixelBufferIOSurfacePropertiesKey;

        let empty = CFDictionary::<CFString, CFType>::empty();
        let attrs_typed = CFDictionary::<CFString, CFDictionary<CFString, CFType>>::from_slices(
            &[unsafe { kCVPixelBufferIOSurfacePropertiesKey }],
            &[&*empty],
        );
        // Safety: `CFDictionary<K, V>` 与不透明 `CFDictionary` 在内存与 ABI 上完全同构。
        let attrs = unsafe { CFRetained::cast_unchecked::<CFDictionary>(attrs_typed) };

        let mut pb_ptr: *mut CVPixelBuffer = null_mut();
        let rc = unsafe {
            CVPixelBufferCreate(
                None,
                32,
                24,
                kCVPixelFormatType_32BGRA,
                Some(&attrs),
                NonNull::from(&mut pb_ptr),
            )
        };
        assert_eq!(rc, kCVReturnSuccess);
        let pb = unsafe { CFRetained::from_raw(NonNull::new(pb_ptr).unwrap()) };
        let surface = CVPixelBufferGetIOSurface(Some(&pb)).expect("应生成底层 IOSurface");
        let port = surface.create_mach_port();
        assert_ne!(port, 0);
        let owned = zhuye_desktop_host::domain::browser::frame::OwnedMachPort::new(port);

        let roundtrip = cv_pixel_buffer_from_mach_port(owned.raw())
            .expect("应能从 Mach Port 重建 CVPixelBuffer");
        assert_eq!(CVPixelBufferGetWidth(&roundtrip), 32);
        assert_eq!(CVPixelBufferGetHeight(&roundtrip), 24);
    }
}
