//! `mach_surface` Metal 420f 转换与 Mach 传输集成单元测试。

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};

use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceAllocSize, kIOSurfaceBytesPerElement,
    kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use zhuye_browser_ipc::mach_surface::{MachRecvEvent, MachSurfaceServer, deallocate_mach_port};

use super::{MachSurfaceClient, PIXEL_FORMAT_420F, PIXEL_FORMAT_BGRA};

#[test]
fn metal_converts_odd_bgra_iosurface_to_420f_and_transfers_over_mach() {
    let w = 129u32;
    let h = 73u32;
    let bpr = (w as usize * 4 + 63) & !63;
    let alloc = bpr * h as usize;
    let src = unsafe {
        let kw = CFNumber::new_i32(w as i32);
        let kh = CFNumber::new_i32(h as i32);
        let kbpr = CFNumber::new_i32(bpr as i32);
        let kbpe = CFNumber::new_i32(4);
        let kfmt = CFNumber::new_i32(PIXEL_FORMAT_BGRA as i32);
        let ksz = CFNumber::new_isize(alloc as isize);
        let keys: [&CFString; 6] = [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerRow,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
            kIOSurfaceAllocSize,
        ];
        let vals: [&CFType; 6] = [
            kw.as_ref(),
            kh.as_ref(),
            kbpr.as_ref(),
            kbpe.as_ref(),
            kfmt.as_ref(),
            ksz.as_ref(),
        ];
        let dict = CFDictionary::from_slices(&keys, &vals);
        IOSurfaceRef::new(dict.as_opaque()).expect("create bgra iosurface")
    };

    unsafe {
        let mut seed = 0u32;
        assert_eq!(src.lock(IOSurfaceLockOptions::empty(), &mut seed), 0);
        let base = src.base_address().as_ptr().cast::<u8>();
        // 写入纯白色 BGRA=(255,255,255,255) 与纯红渐变像素以检验 BT.601 Y/CbCr 转换。
        for y in 0..h as usize {
            let row = std::slice::from_raw_parts_mut(base.add(y * bpr), w as usize * 4);
            for x in 0..w as usize {
                let off = x * 4;
                if x < 64 {
                    row[off..off + 4].copy_from_slice(&[255, 255, 255, 255]);
                } else {
                    row[off..off + 4].copy_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        assert_eq!(src.unlock(IOSurfaceLockOptions::empty(), &mut seed), 0);
    }

    let svc = format!("com.asketisch.zhuye.host_metal_test.{}", std::process::id());
    let cookie = 0x1122_3344_5566_7788u64;
    let server = MachSurfaceServer::bind(svc.clone(), cookie).expect("bind mach");
    let client = MachSurfaceClient::connect_with(&svc, cookie).expect("connect metal client");

    let raw_ptr: *mut c_void = ((&*src) as *const IOSurfaceRef).cast_mut().cast::<c_void>();
    assert!(
        client
            .publish_io_surface(7, raw_ptr, w, h, 2.0)
            .expect("publish")
    );

    let MachRecvEvent::Frame(rx) = server.recv_frame(std::process::id()) else {
        panic!("expected mach surface frame");
    };
    assert_eq!(rx.tab_slot, 7);
    assert_eq!(rx.width, w);
    assert_eq!(rx.height, h);

    let dst = IOSurfaceRef::lookup_from_mach_port(rx.mach_port).expect("lookup dst");
    deallocate_mach_port(rx.mach_port);
    assert_eq!(dst.pixel_format(), PIXEL_FORMAT_420F);
    assert_eq!(dst.plane_count(), 2);
    assert_eq!(dst.width(), w as usize);
    assert_eq!(dst.height(), h as usize);

    unsafe {
        let mut seed = 0u32;
        assert_eq!(dst.lock(IOSurfaceLockOptions::ReadOnly, &mut seed), 0);
        let y_ptr = dst.base_address_of_plane(0).as_ptr().cast::<u8>();
        let uv_ptr = dst.base_address_of_plane(1).as_ptr().cast::<u8>();
        let y_white = *y_ptr.add(10 * dst.bytes_per_row_of_plane(0) + 10);
        let uv_w_off = 5 * dst.bytes_per_row_of_plane(1) + 5 * 2;
        let cb_white = *uv_ptr.add(uv_w_off);
        let cr_white = *uv_ptr.add(uv_w_off + 1);
        assert!(y_white >= 252, "expected white Y ~255, got {y_white}");
        assert!((cb_white as i32 - 128).abs() <= 2);
        assert!((cr_white as i32 - 128).abs() <= 2);

        let y_red = *y_ptr.add(10 * dst.bytes_per_row_of_plane(0) + 100);
        let uv_r_off = 5 * dst.bytes_per_row_of_plane(1) + 50 * 2;
        let cb_red = *uv_ptr.add(uv_r_off);
        let cr_red = *uv_ptr.add(uv_r_off + 1);
        assert!((y_red as i32 - 76).abs() <= 3, "got y_red={y_red}");
        assert!((cb_red as i32 - 85).abs() <= 3, "got cb_red={cb_red}");
        assert!(cr_red >= 252, "got cr_red={cr_red}");
        assert_eq!(dst.unlock(IOSurfaceLockOptions::ReadOnly, &mut seed), 0);
    }

    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        fn CVPixelBufferCreateWithIOSurface(
            allocator: *const c_void,
            surface: NonNull<IOSurfaceRef>,
            attributes: *const c_void,
            out: *mut *mut c_void,
        ) -> i32;
        fn CFRelease(cf: *mut c_void);
    }
    unsafe {
        let mut pb: *mut c_void = null_mut();
        let ptr = NonNull::from(&*dst);
        let rc = CVPixelBufferCreateWithIOSurface(std::ptr::null(), ptr, std::ptr::null(), &mut pb);
        assert_eq!(rc, 0, "CVPixelBufferCreateWithIOSurface failed: {rc}");
        assert!(!pb.is_null());
        CFRelease(pb);
    }
    server.close();
}
