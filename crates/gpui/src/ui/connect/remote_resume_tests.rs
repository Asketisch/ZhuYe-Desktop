//! SSH Remote v2 高级交互端到端测试：`known_hosts` 公钥不匹配拦截、意外断线保留及 `ChatView --resume` 重连。

use gpui_kit::{Entity, VisualTestContext};
// 真实用例仅 Unix 可跑：以下导入与 `settle` / `click` / `EnvGuard` 随之门控，避免 Windows 下未使用告警
#[cfg(unix)]
use gpui_kit::{Modifiers, px};
#[cfg(unix)]
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::ui::HarnessAppShell;
#[cfg(unix)]
use crate::ui::nav::{NavController, NavRoute};

#[cfg(unix)]
fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}

#[cfg(unix)]
fn click(vcx: &mut VisualTestContext, id: &'static str) {
    settle(vcx);
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在按钮 `{id}`"))
        .center();
    vcx.simulate_mouse_move(pt, None, Modifiers::default());
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

#[cfg(unix)]
struct EnvGuard {
    prev_ssh: Option<std::ffi::OsString>,
    prev_kh: Option<std::ffi::OsString>,
    host_name: String,
    sid: String,
    rt: HostRuntime,
}

#[cfg(unix)]
impl Drop for EnvGuard {
    fn drop(&mut self) {
        let _ = self.rt.block_on(services::connect::remote_disconnect(
            &self.rt.agent,
            &self.sid,
        ));
        let _ = self.rt.block_on(services::connect::remove_remote_host(
            &self.rt.agent,
            &self.host_name,
        ));
        unsafe {
            match &self.prev_ssh {
                Some(v) => std::env::set_var("ZHUYE_REMOTE_SSH_BIN", v),
                None => std::env::remove_var("ZHUYE_REMOTE_SSH_BIN"),
            }
            match &self.prev_kh {
                Some(v) => std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", v),
                None => std::env::remove_var("ZHUYE_REMOTE_KNOWN_HOSTS"),
            }
        }
    }
}

#[cfg(unix)]
pub(super) fn verify_mismatch_and_disconnect_resume(
    vcx: &mut VisualTestContext,
    rt: &HostRuntime,
    shell: &Entity<HarnessAppShell>,
) {
    use std::os::unix::fs::PermissionsExt;

    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(1600.0)));
    let alias = format!("e2e-res-{}", uuid::Uuid::new_v4().simple());
    let bad_alias = format!("{alias}-bad");
    let sid_str = "22222222-2222-4222-8222-222222222222".to_string();
    let _guard = EnvGuard {
        prev_ssh: std::env::var_os("ZHUYE_REMOTE_SSH_BIN"),
        prev_kh: std::env::var_os("ZHUYE_REMOTE_KNOWN_HOSTS"),
        host_name: alias.clone(),
        sid: sid_str.clone(),
        rt: rt.clone(),
    };

    let tmp_dir = tempfile::tempdir().expect("temp dir");
    let kh_file = tmp_dir.path().join("known_hosts");
    let drop_flag = tmp_dir.path().join("drop_once");
    let resumed_flag = tmp_dir.path().join("saw_resume");
    std::fs::write(
        &kh_file,
        "[mismatch.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMismatchOldKey0001\n\
         [resume.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIResumeTrustedKey01\n",
    )
    .expect("seed known_hosts");
    std::fs::write(&drop_flag, "1").expect("seed drop flag");

    let sid = zhuye_protocol::ThreadId::parse_str(&sid_str).expect("uuid");
    let init_ev = zhuye_protocol::Event::new(
        "",
        zhuye_protocol::EventMsg::SessionConfigured(zhuye_protocol::item::SessionConfiguredEvent {
            session_id: sid,
            model: "stub/resume-model".into(),
            provider: "stub".into(),
            approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
            sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
            context_window_size: None,
            protocol_version: 0,
            capabilities: Vec::new(),
        }),
    );
    let init_json = serde_json::to_string(&init_ev).expect("serialize init");

    let ssh_stub = tmp_dir.path().join("ssh");
    let keyscan_stub = tmp_dir.path().join("ssh-keyscan");
    let keygen_stub = tmp_dir.path().join("ssh-keygen");
    std::fs::write(
        &keyscan_stub,
        "#!/bin/sh\n\
         case \"$*\" in\n\
           *resume.local*) echo '[resume.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIResumeTrustedKey01' ;;\n\
           *) echo '[mismatch.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINewRotatedKey0002' ;;\n\
         esac\n",
    )
    .expect("keyscan");
    std::fs::write(
        &keygen_stub,
        "#!/bin/sh\n\
         if [ \"$1\" = \"-F\" ]; then\n\
           shift; entry=\"$1\"; shift; file=\"\"; [ \"$1\" = \"-f\" ] && file=\"$2\"\n\
           grep -F \"$entry\" \"$file\" 2>/dev/null && exit 0 || exit 1\n\
         fi\n\
         echo '256 SHA256:MismatchOrOtherFp stub (ED25519)'\n",
    )
    .expect("keygen");
    std::fs::write(
        &ssh_stub,
        format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *pwd*) echo '/tmp'; exit 0 ;;\n\
               *serve*)\n\
                 printf '%s\\n' '{init_json}'\n\
                 case \"$cmd\" in *--resume*) touch '{rf}' ;; esac\n\
                 if [ -f '{df}' ]; then rm -f '{df}'; sleep 0.2; exit 255; fi\n\
                 sleep 5; exit 0 ;;\n\
               *) exit 0 ;;\n\
             esac\n",
            rf = resumed_flag.display(),
            df = drop_flag.display(),
        ),
    )
    .expect("ssh");
    for p in [&ssh_stub, &keyscan_stub, &keygen_stub] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    unsafe {
        std::env::set_var("ZHUYE_REMOTE_SSH_BIN", &ssh_stub);
        std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", &kh_file);
    }

    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    // 1. Mismatch 主机密钥必须打开冲突警示弹窗且隐藏「信任并继续」按钮
    vcx.update(|_, cx| NavController::navigate(NavRoute::Remote, cx));
    settle(vcx);
    let remote_ent = vcx.read(|cx| shell.read(cx).remote_page.clone().expect("remote page"));
    rt.block_on(services::connect::save_remote_host_options(
        &rt.agent,
        bad_alias.clone(),
        "mismatch.local".into(),
        Some(2222),
        Some("dev".into()),
        None,
        false,
        None,
        None,
    ))
    .expect("save bad host");
    rt.block_on(services::connect::save_remote_host_options(
        &rt.agent,
        alias.clone(),
        "resume.local".into(),
        Some(2222),
        Some("dev".into()),
        None,
        false,
        None,
        None,
    ))
    .expect("save resume host");
    vcx.update(|_, cx| remote_ent.update(cx, |v, cx| v.refresh(cx)));
    // 修复原因/依据：并发全量 UI 测试下 current_thread Tokio 调度与 tailscale/ssh 子进程受负载延迟，放宽轮询上限并保持就绪即退。
    for _ in 0..200 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(vcx);
        if vcx.read(|cx| {
            remote_ent.read(cx).tailscale.is_some()
                && remote_ent
                    .read(cx)
                    .hosts
                    .iter()
                    .any(|h| h.name == bad_alias)
        }) {
            break;
        }
    }
    let bad_tst: &'static str = Box::leak(format!("ssh-tst-{bad_alias}").into_boxed_str());
    click(vcx, bad_tst);
    for _ in 0..400 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(vcx);
        if vcx.read(|cx| remote_ent.read(cx).kh_prompt.is_some()) {
            break;
        }
    }
    vcx.read(|cx| {
        let p = remote_ent
            .read(cx)
            .kh_prompt
            .as_ref()
            .expect("mismatch prompt");
        assert!(p.mismatch, "密钥不一致必须标记 mismatch=true");
    });
    assert!(
        vcx.debug_bounds("kh-trust").is_none(),
        "密钥冲突弹窗严禁展示信任按钮"
    );
    click(vcx, "kh-cancel");
    let _ = rt.block_on(services::connect::remove_remote_host(&rt.agent, &bad_alias));

    // 2. 已信任主机建连并进入 ChatView -> SSH 意外断线后保留会话并展示一键 --resume 横幅
    let good_con: &'static str = Box::leak(format!("ssh-con-{alias}").into_boxed_str());
    click(vcx, good_con);
    for _ in 0..400 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(20)).await });
        settle(vcx);
        if !rt
            .block_on(services::connect::list_remote_sessions(&rt.agent))
            .is_empty()
            && vcx.read(|cx| !remote_ent.read(cx).sessions.is_empty())
        {
            break;
        }
    }
    vcx.read(|cx| {
        let v = remote_ent.read(cx);
        assert!(
            v.sessions.iter().any(|s| s.sid == sid_str),
            "会话应已登记并渲染: probe_msg={:?}, sessions={:?}, kh_prompt={:?}",
            v.probe_msg,
            v.sessions,
            v.kh_prompt.as_ref().map(|p| (&p.entry, p.mismatch)),
        );
    });
    let chat_btn: &'static str = Box::leak(format!("rs-chat-{sid_str}").into_boxed_str());
    click(vcx, chat_btn);
    for _ in 0..200 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(20)).await });
        settle(vcx);
        if vcx.debug_bounds("chat-remote-resume").is_some() {
            break;
        }
    }
    assert!(
        vcx.debug_bounds("chat-remote-resume").is_some(),
        "SSH 断线后 ChatView 必须保留会话并显示一键 --resume 重连横幅"
    );

    // 3. 点击重连按钮 -> 拉起 `zhuye serve --resume <sid>` 并消除断线横幅
    click(vcx, "chat-remote-resume");
    for _ in 0..400 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(20)).await });
        settle(vcx);
        if resumed_flag.exists() && vcx.debug_bounds("chat-remote-resume").is_none() {
            break;
        }
    }
    assert!(
        resumed_flag.exists(),
        "重连必须携带 --resume 参数启动远端会话"
    );
    assert!(
        vcx.debug_bounds("chat-remote-resume").is_none(),
        "重连成功后应自动消除断线横幅"
    );
}

#[cfg(not(unix))]
pub(super) fn verify_mismatch_and_disconnect_resume(
    _vcx: &mut VisualTestContext,
    _rt: &HostRuntime,
    _shell: &Entity<HarnessAppShell>,
) {
}
