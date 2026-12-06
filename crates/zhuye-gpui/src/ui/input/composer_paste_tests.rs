//! Composer 剪贴板图片粘贴单元测试与无头 GPUI 交互回归测试。

use std::io::Cursor;

use gpui_kit::{
    ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Focusable as _, Image,
    ImageFormat, Modifiers, TestAppContext, VisualTestContext, px,
};
use image::{DynamicImage, ImageFormat as CrateImageFormat, Rgba, RgbaImage};
use zhuye_protocol::event_msg::{EventMsg, TurnStartedEvent};
use zhuye_protocol::{Event, TurnId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::UserAttachmentMeta;
use crate::stores::{AgentStoreHandle, TurnItem};
use crate::ui::input::composer::StagedAttachment;
use crate::ui::input::paste::{
    ClipboardExtract, MAX_IMAGE_BYTES, PasteError, encoded_image_to_staged,
    extract_clipboard_attachments,
};
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn make_encoded_sample(fmt: CrateImageFormat) -> Vec<u8> {
    let img = RgbaImage::from_pixel(4, 4, Rgba([220, 88, 42, 255]));
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, fmt)
        .expect("构造测试编码图片失败");
    buf.into_inner()
}

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn focus_composer_textarea(
    vcx: &mut VisualTestContext,
    composer: &gpui_kit::Entity<crate::ui::input::ComposerView>,
) {
    let comp = composer.clone();
    vcx.update(|window, cx| {
        comp.update(cx, |view, cx| {
            view.textarea.update(cx, |ta, cx| {
                ta.focus_handle(cx).focus(window, cx);
            });
        });
    });
    settle(vcx);
}

fn paste_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    }
}

#[test]
fn encoded_image_to_staged_handles_png_tiff_bmp_svg_and_limits() {
    let png_bytes = make_encoded_sample(CrateImageFormat::Png);
    let png_att = encoded_image_to_staged(png_bytes.clone(), ImageFormat::Png, 1).unwrap();
    match png_att {
        StagedAttachment::Image {
            name,
            mime,
            bytes,
            data_url,
            thumb,
        } => {
            assert_eq!(name, "paste-1.png");
            assert_eq!(mime, "image/png");
            assert_eq!(bytes, png_bytes);
            assert!(data_url.starts_with("data:image/png;base64,"));
            assert!(thumb.is_some(), "有效 PNG 应生成内存缩略图");
        }
        other => panic!("应生成 Image 附件，实际={other:?}"),
    }

    let tiff_bytes = make_encoded_sample(CrateImageFormat::Tiff);
    let tiff_att = encoded_image_to_staged(tiff_bytes, ImageFormat::Tiff, 2).unwrap();
    match tiff_att {
        StagedAttachment::Image {
            name,
            mime,
            bytes,
            thumb,
            ..
        } => {
            assert_eq!(name, "paste-2.png");
            assert_eq!(mime, "image/png");
            assert!(
                bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "TIFF 剪贴板图片必须转码为标准 PNG"
            );
            assert!(thumb.is_some());
        }
        other => panic!("TIFF 应转为 PNG Image 附件，实际={other:?}"),
    }

    let bmp_bytes = make_encoded_sample(CrateImageFormat::Bmp);
    let bmp_att = encoded_image_to_staged(bmp_bytes, ImageFormat::Bmp, 3).unwrap();
    match bmp_att {
        StagedAttachment::Image {
            name, mime, bytes, ..
        } => {
            assert_eq!(name, "paste-3.png");
            assert_eq!(mime, "image/png");
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        other => panic!("BMP 应转为 PNG Image 附件，实际={other:?}"),
    }

    let svg_bytes = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#ff5500"/></svg>"##.to_vec();
    let svg_att = encoded_image_to_staged(svg_bytes, ImageFormat::Svg, 4).unwrap();
    match svg_att {
        StagedAttachment::Image {
            name, mime, bytes, ..
        } => {
            assert_eq!(name, "paste-4.png");
            assert_eq!(mime, "image/png");
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        other => panic!("SVG 剪贴板项应光栅化为 PNG Image 附件，实际={other:?}"),
    }

    assert!(matches!(
        encoded_image_to_staged(Vec::new(), ImageFormat::Png, 5),
        Err(PasteError::DecodeFailed(_))
    ));
    assert!(matches!(
        encoded_image_to_staged(b"not-a-tiff".to_vec(), ImageFormat::Tiff, 6),
        Err(PasteError::DecodeFailed(_))
    ));
    assert_eq!(
        encoded_image_to_staged(vec![1u8; MAX_IMAGE_BYTES + 1], ImageFormat::Png, 7).unwrap_err(),
        PasteError::TooLarge {
            size: MAX_IMAGE_BYTES + 1
        }
    );
}

#[test]
fn extract_clipboard_attachments_prioritizes_paths_and_numbers_images() {
    let paths_clip = ClipboardItem {
        entries: vec![
            ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![std::path::PathBuf::from("/tmp/example.png")].into(),
            )),
            ClipboardEntry::String(ClipboardString::new("example.png".into())),
        ],
    };
    assert!(matches!(
        extract_clipboard_attachments(&paths_clip, 1),
        ClipboardExtract::Paths(ref p) if p.len() == 1 && p[0].ends_with("example.png")
    ));

    let img_clip = ClipboardItem {
        entries: vec![
            ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                make_encoded_sample(CrateImageFormat::Png),
            )),
            ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Jpeg,
                make_encoded_sample(CrateImageFormat::Jpeg),
            )),
        ],
    };
    match extract_clipboard_attachments(&img_clip, 5) {
        ClipboardExtract::Images(list) => {
            assert_eq!(list.len(), 2);
            match &list[0] {
                Ok(StagedAttachment::Image { name, mime, .. }) => {
                    assert_eq!(name, "paste-5.png");
                    assert_eq!(mime, "image/png");
                }
                other => panic!("预期第一张为 paste-5.png，实际={other:?}"),
            }
            match &list[1] {
                Ok(StagedAttachment::Image { name, mime, .. }) => {
                    assert_eq!(name, "paste-6.jpg");
                    assert_eq!(mime, "image/jpeg");
                }
                other => panic!("预期第二张为 paste-6.jpg，实际={other:?}"),
            }
        }
        other => panic!("预期提取两张图片，实际={other:?}"),
    }

    let text_clip = ClipboardItem::new_string("hello world".into());
    assert!(matches!(
        extract_clipboard_attachments(&text_clip, 1),
        ClipboardExtract::None
    ));
}

#[gpui_kit::test]
async fn composer_paste_clipboard_images_finder_files_and_text_end_to_end(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    focus_composer_textarea(&mut vcx, &composer);

    // 1. 粘贴 PNG 截图：应暂存附件并生成缩略图，输入框保持为空
    let png_img = Image::from_bytes(ImageFormat::Png, make_encoded_sample(CrateImageFormat::Png));
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&png_img));
    });
    vcx.simulate_keystrokes(paste_shortcut());
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.attachments.len(), 1, "粘贴 PNG 截图应暂存 1 个附件");
        assert!(
            comp.textarea.read(cx).value().is_empty(),
            "粘贴图片不应在输入框写入文本"
        );
        match &comp.attachments[0] {
            StagedAttachment::Image {
                name, mime, thumb, ..
            } => {
                assert_eq!(name, "paste-1.png");
                assert_eq!(mime, "image/png");
                assert!(thumb.is_some());
            }
            other => panic!("预期暂存 Image 附件，实际={other:?}"),
        }
    });
    assert!(
        vcx.debug_bounds("att-chip-0").is_some(),
        "应渲染附件胶囊 att-chip-0"
    );
    assert!(
        vcx.debug_bounds("att-thumb-0").is_some(),
        "应渲染图片缩略图 att-thumb-0"
    );

    // 2. 通过编辑菜单 Paste 动作粘贴 macOS TIFF 截图：应自动转码为 PNG
    let tiff_img = Image::from_bytes(
        ImageFormat::Tiff,
        make_encoded_sample(CrateImageFormat::Tiff),
    );
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&tiff_img));
    });
    vcx.dispatch_action(crate::os::actions::Paste);
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.attachments.len(), 2);
        match &comp.attachments[1] {
            StagedAttachment::Image {
                name,
                mime,
                bytes,
                thumb,
                ..
            } => {
                assert_eq!(name, "paste-2.png");
                assert_eq!(mime, "image/png");
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert!(thumb.is_some());
            }
            other => panic!("TIFF 菜单粘贴应转为 PNG，实际={other:?}"),
        }
    });

    // 3. 粘贴普通文本：不新增附件，文本正常写入输入框
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("请对比两张截图".into()));
    });
    vcx.simulate_keystrokes(paste_shortcut());
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.attachments.len(), 2, "粘贴纯文本不得追加附件");
        assert_eq!(comp.textarea.read(cx).value().to_string(), "请对比两张截图");
    });

    // 4. 粘贴 Finder 复制的本地图片文件（含同名文本项）：仅暂存图片，不插入文件名文本
    let dir = tempfile::tempdir().expect("创建临时目录失败");
    let shot_path = dir.path().join("screen-cap.png");
    std::fs::write(&shot_path, make_encoded_sample(CrateImageFormat::Png))
        .expect("写入测试 PNG 失败");
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(vec![shot_path.clone()].into())),
                ClipboardEntry::String(ClipboardString::new("screen-cap.png".into())),
            ],
        });
    });
    vcx.simulate_keystrokes(paste_shortcut());
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.attachments.len(), 3);
        assert_eq!(
            comp.textarea.read(cx).value().to_string(),
            "请对比两张截图",
            "粘贴文件时不得插入 Finder 附带的文件名字符串"
        );
        match &comp.attachments[2] {
            StagedAttachment::Image { name, thumb, .. } => {
                assert_eq!(name, "screen-cap.png");
                assert!(thumb.is_some());
            }
            other => panic!("预期 Finder 图片文件暂存为 Image，实际={other:?}"),
        }
    });

    // 5. 点击附件胶囊关闭按钮移除第一张图，并验证菜单 Paste 仍可转发纯文本
    let rm0 = vcx
        .debug_bounds("att-rm-0")
        .expect("应存在移除按钮 att-rm-0");
    vcx.simulate_click(rm0.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("差异".into()));
    });
    vcx.dispatch_action(crate::os::actions::Paste);
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.attachments.len(), 2);
        assert_eq!(
            comp.textarea.read(cx).value().to_string(),
            "请对比两张截图差异"
        );
    });
}

#[gpui_kit::test]
async fn composer_paste_image_without_text_enables_send_and_submits_turn(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        NavController::open_session("sess-img-submit", cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-img-submit".to_string(), &[], &agent, cx);
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-init",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id: TurnId::new(),
                        user_message_id: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    focus_composer_textarea(&mut vcx, &composer);

    let png_img = Image::from_bytes(ImageFormat::Png, make_encoded_sample(CrateImageFormat::Png));
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&png_img));
    });
    vcx.simulate_keystrokes(paste_shortcut());
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert!(comp.textarea.read(cx).value().is_empty());
        assert_eq!(
            comp.attachments.len(),
            1,
            "仅粘贴图片（无文字）应已暂存图片"
        );
    });

    // 即使在运行态（排队提交），点击分体发送主按钮也应消费暂存图片并清空附件条
    let send_btn = vcx
        .debug_bounds("comp-send-btn")
        .or_else(|| vcx.debug_bounds("comp-send-split"))
        .expect("应存在发送主按钮 comp-send-btn");
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert!(
            comp.attachments.is_empty(),
            "提交后应清空已暂存的粘贴图片附件"
        );
        let st = store.read(cx).state();
        assert_eq!(st.queued_messages().len(), 1, "运行态纯图片提交应进入队列");
        assert!(
            !st.queued_messages()[0].items.is_empty(),
            "排队消息应包含 UserInputItem::Image"
        );
    });

    // 清空后再开一个无运行中 turn 的空闲会话，验证真实提交流录下 UserAttachments
    vcx.update(|_, cx| {
        NavController::open_session("sess-img-idle", cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-img-idle".to_string(), &[], &agent, cx);
        });
    });
    focus_composer_textarea(&mut vcx, &composer);
    vcx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&png_img));
    });
    vcx.simulate_keystrokes(paste_shortcut());
    settle(&mut vcx);

    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| comp.submit(window, cx));
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        assert!(composer.read(cx).attachments.is_empty());
        let st = store.read(cx).state();
        let has_user_img = st.turns().iter().any(|turn| {
            turn.items.iter().any(|item| match item {
                TurnItem::UserAttachments { attachments } => attachments
                    .iter()
                    .any(|a| matches!(a, UserAttachmentMeta::Image { .. })),
                _ => false,
            })
        });
        assert!(
            has_user_img,
            "空闲会话提交粘贴图片后，turns 中应记录 UserAttachments::Image，实际={:?}",
            st.turns()
        );
    });
}
