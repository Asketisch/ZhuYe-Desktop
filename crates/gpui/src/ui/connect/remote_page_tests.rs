//! `RemotePageView`（`NavRoute::Remote`）端到端测试：Daemon 配置、HTTP `/status` 鉴权与 SSH 会话闭环。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}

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

struct RemoteTestGuard {
    prev_ssh: Option<std::ffi::OsString>,
    prev_kh: Option<std::ffi::OsString>,
    host_name: String,
    rt: HostRuntime,
}

impl Drop for RemoteTestGuard {
    fn drop(&mut self) {
        self.rt
            .block_on(services::connect::status_server_stop(&self.rt.agent));
        let _ = self.rt.block_on(services::connect::remove_remote_host(
            &self.rt.agent,
            &self.host_name,
        ));
        // 测试隔离恢复 env（本测试集在单进程沙箱运行）。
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

#[gpui_kit::test]
async fn remote_page_daemon_status_server_and_ssh_host_lifecycle_end_to_end(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(1600.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _env_permit = rt
        .block_on(crate::ui::tests::REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire remote test env semaphore");
    let host_alias = format!("e2e-ssh-{}", uuid::Uuid::new_v4().simple());
    let _guard = RemoteTestGuard {
        prev_ssh: std::env::var_os("ZHUYE_REMOTE_SSH_BIN"),
        prev_kh: std::env::var_os("ZHUYE_REMOTE_KNOWN_HOSTS"),
        host_name: host_alias.clone(),
        rt: rt.clone(),
    };

    // 初始未安装 `remote-connect` 扩展时，RemotePage 应显示扩展安装引导而不得暴露远端控制卡片。
    vcx.update(|_, cx| NavController::navigate(NavRoute::Remote, cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("remote-ext-gate").is_some(),
        "未安装扩展前应展示安装引导卡"
    );
    assert!(
        vcx.debug_bounds("rem-stat-toggle").is_none(),
        "未安装扩展前不得启动或暴露远端控制面板"
    );

    // 挂载测试用 Sidecar 后刷新页面，进入完整远端控制台回归测试。
    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    let remote_ent = vcx.read(|cx| {
        shell
            .read(cx)
            .remote_page
            .clone()
            .expect("remote_page mounted")
    });
    vcx.update(|_, cx| remote_ent.update(cx, |v, cx| v.refresh(cx)));
    settle(&mut vcx);
    // 等待异步 refresh 中的 Tailscale 探测完成并排版落位，避免后续点击期间列表纵向跳位。
    for _ in 0..80 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(&mut vcx);
        if vcx.read(|cx| remote_ent.read(cx).tailscale.is_some()) {
            break;
        }
    }

    // 1. 保存 Remote Daemon 配置并启停真实 HTTP `/status` 服务器（401 未鉴权 / 200 带 Token）
    vcx.update(|window, cx| {
        remote_ent.update(cx, |v, cx| {
            v.host_in
                .update(cx, |s, cx| s.set_value("127.0.0.1", window, cx));
            v.port_in.update(cx, |s, cx| s.set_value("0", window, cx));
            v.token_in
                .update(cx, |s, cx| s.set_value("e2e-status-tok", window, cx));
        });
    });
    settle(&mut vcx);
    click(&mut vcx, "rem-save");

    let snap = services::connect::get_remote_config(&rt.agent);
    assert!(snap.is_ready);
    assert!(snap.has_auth_token);

    click(&mut vcx, "rem-stat-toggle");
    for _ in 0..40 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        let ui_ready = vcx.read(|cx| remote_ent.read(cx).status_port.is_some());
        if ui_ready && services::connect::status_server_state(&rt.agent).is_some() {
            break;
        }
    }
    let port = services::connect::status_server_state(&rt.agent).expect("HTTP /status 应已启动");
    let (unauth_code, auth_code, body) = rt.block_on(async move {
        let client = reqwest::Client::builder()
            .pool_max_idle_per_host(0)
            .build()
            .expect("reqwest client");
        let url = format!("http://127.0.0.1:{port}/status");
        let r1 = client
            .get(&url)
            .header("Connection", "close")
            .send()
            .await
            .expect("get unauth");
        let r2 = client
            .get(&url)
            .header("Connection", "close")
            .header("Authorization", "Bearer e2e-status-tok")
            .send()
            .await
            .expect("get auth");
        let c1 = r1.status().as_u16();
        let c2 = r2.status().as_u16();
        let text = r2.text().await.unwrap_or_default();
        (c1, c2, text)
    });
    assert_eq!(unauth_code, 401, "未携带 Token 访问 /status 必须返回 401");
    assert_eq!(
        auth_code, 200,
        "携带正确 Bearer Token 访问 /status 应返回 200"
    );
    assert!(body.contains("model"), "/status 响应应包含诊断字段");

    click(&mut vcx, "rem-stat-toggle");
    for _ in 0..60 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(&mut vcx);
        let ui_stopped = vcx.read(|cx| remote_ent.read(cx).status_port.is_none());
        if ui_stopped && services::connect::status_server_state(&rt.agent).is_none() {
            break;
        }
    }
    assert!(services::connect::status_server_state(&rt.agent).is_none());

    // 2. SSH 远程主机添加、stub-ssh 探测（含 known_hosts 弹窗信任）、建连（空 cwd 默认 $HOME）、设前台与断开全链路
    vcx.update(|window, cx| {
        remote_ent.update(cx, |v, cx| {
            v.ssh_name_in
                .update(cx, |s, cx| s.set_value(host_alias.clone(), window, cx));
            v.ssh_host_in
                .update(cx, |s, cx| s.set_value("stub.remote.local", window, cx));
            v.ssh_port_in
                .update(cx, |s, cx| s.set_value("2222", window, cx));
            v.ssh_user_in
                .update(cx, |s, cx| s.set_value("dev", window, cx));
            v.ssh_pass_in
                .update(cx, |s, cx| s.set_value("e2e-ssh-secret", window, cx));
        });
    });
    settle(&mut vcx);
    click(&mut vcx, "ssh-add");
    for _ in 0..60 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if vcx.read(|cx| {
            remote_ent
                .read(cx)
                .hosts
                .iter()
                .any(|h| h.name == host_alias)
        }) {
            break;
        }
    }

    let saved_hosts = rt
        .block_on(services::connect::list_remote_hosts(&rt.agent))
        .expect("list remote hosts");
    assert!(
        saved_hosts
            .iter()
            .any(|h| h.name == host_alias && h.has_password),
        "保存后 SSH 主机注册表应包含新主机且标记 has_password"
    );

    {
        let tmp_bin_dir = tempfile::tempdir().expect("stub ssh dir");
        let kh_file = tmp_bin_dir.path().join("known_hosts");
        let sid = zhuye_protocol::ThreadId::parse_str("11111111-1111-4111-8111-111111111111")
            .expect("valid uuid");
        let pre_ev = zhuye_protocol::Event::new(
            "",
            zhuye_protocol::EventMsg::PluginsConfigured(
                zhuye_protocol::PluginsConfiguredEvent::default(),
            ),
        );
        let init_ev = zhuye_protocol::Event::new(
            "",
            zhuye_protocol::EventMsg::SessionConfigured(
                zhuye_protocol::item::SessionConfiguredEvent {
                    session_id: sid,
                    model: "stub/ssh-model".into(),
                    provider: "stub".into(),
                    approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                    sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                    context_window_size: None,
                    protocol_version: 0,
                    capabilities: Vec::new(),
                },
            ),
        );
        let pre_json = serde_json::to_string(&pre_ev).expect("serialize pre event");
        let init_json = serde_json::to_string(&init_ev).expect("serialize init event");

        let sub_ver = services::connect::upstream_submodule_version();
        #[cfg(unix)]
        let ssh_stub = {
            use std::os::unix::fs::PermissionsExt;
            let ssh_stub = tmp_bin_dir.path().join("ssh");
            let keyscan_stub = tmp_bin_dir.path().join("ssh-keyscan");
            let keygen_stub = tmp_bin_dir.path().join("ssh-keygen");
            let script = format!(
                "#!/bin/sh\n\
                 cmd=\"$*\"\n\
                 case \"$cmd\" in\n\
                   *--version*) [ \"$ZHUYE_SSH_ASKPASS_SECRET\" = \"e2e-ssh-secret\" ] || exit 9; echo 'zhuye {sub_ver}'; exit 0 ;;\n\
                   *pwd*) echo '/tmp'; exit 0 ;;\n\
                   *serve*) [ \"$ZHUYE_SSH_ASKPASS_SECRET\" = \"e2e-ssh-secret\" ] || exit 9; printf '%s\\n%s\\n' '{pre_json}' '{init_json}'; sleep 5; exit 0 ;;\n\
                   *) cat >/dev/null 2>&1 || true; exit 0 ;;\n\
                 esac\n"
            );
            std::fs::write(&ssh_stub, script).expect("write stub ssh");
            std::fs::write(
                &keyscan_stub,
                "#!/bin/sh\necho '[stub.remote.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubE2eKeyData001'\n",
            )
            .expect("write stub keyscan");
            std::fs::write(
                &keygen_stub,
                "#!/bin/sh\n\
                 if [ \"$1\" = \"-F\" ]; then\n\
                   shift; entry=\"$1\"; shift; file=\"\"; [ \"$1\" = \"-f\" ] && file=\"$2\"\n\
                   [ -n \"$file\" ] && grep -F \"$entry\" \"$file\" 2>/dev/null && exit 0 || exit 1\n\
                 fi\n\
                 echo '256 SHA256:StubFpE2eTestKey01 [stub.remote.local]:2222 (ED25519)'\n",
            )
            .expect("write stub keygen");
            for p in [&ssh_stub, &keyscan_stub, &keygen_stub] {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod stub tool");
            }
            ssh_stub
        };

        #[cfg(windows)]
        let ssh_stub = {
            let ps1 = tmp_bin_dir.path().join("ssh_stub.ps1");
            let cmd_wrap = tmp_bin_dir.path().join("ssh.cmd");
            let ps_body = format!(
                "$cmd = $args -join ' '\n\
                 if ($cmd -like '*--version*') {{ if ($env:ZHUYE_SSH_ASKPASS_SECRET -ne 'e2e-ssh-secret') {{ exit 9 }}; Write-Output 'zhuye {sub_ver}'; exit 0 }}\n\
                 if ($cmd -like '*pwd*') {{ Write-Output '/tmp'; exit 0 }}\n\
                 if ($cmd -like '*serve*') {{ if ($env:ZHUYE_SSH_ASKPASS_SECRET -ne 'e2e-ssh-secret') {{ exit 9 }}; Write-Output '{pre}'; Write-Output '{init}'; Start-Sleep -Seconds 5; exit 0 }}\n\
                 exit 0\n",
                pre = pre_json.replace('\'', "''"),
                init = init_json.replace('\'', "''"),
                sub_ver = sub_ver,
            );
            std::fs::write(&ps1, ps_body).expect("write win ps1 stub");
            std::fs::write(
                &cmd_wrap,
                "@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0ssh_stub.ps1\" %*\r\n",
            )
            .expect("write win cmd wrapper");
            cmd_wrap
        };

        unsafe {
            std::env::set_var("ZHUYE_REMOTE_SSH_BIN", &ssh_stub);
            std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", &kh_file);
        }

        let tst_id: &'static str = Box::leak(format!("ssh-tst-{host_alias}").into_boxed_str());
        click(&mut vcx, tst_id);
        for _ in 0..80 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            });
            settle(&mut vcx);
            let done = vcx.read(|cx| {
                remote_ent.read(cx).kh_prompt.is_some() || remote_ent.read(cx).probe_msg.is_some()
            });
            if done {
                break;
            }
        }
        if vcx.read(|cx| remote_ent.read(cx).kh_prompt.is_some()) {
            assert!(
                vcx.debug_bounds("kh-trust").is_some(),
                "首次探测应展示 known_hosts 信任按钮"
            );
            click(&mut vcx, "kh-trust");
            for _ in 0..80 {
                rt.block_on(async {
                    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                });
                settle(&mut vcx);
                if vcx.read(|cx| remote_ent.read(cx).probe_msg.is_some()) {
                    break;
                }
            }
            assert!(
                std::fs::read_to_string(&kh_file)
                    .unwrap_or_default()
                    .contains("[stub.remote.local]:2222"),
                "点击信任并继续应写入 known_hosts"
            );
        }
        vcx.read(|cx| {
            let msg = remote_ent.read(cx).probe_msg.as_deref().unwrap_or("");
            assert!(msg.contains(sub_ver), "探测应返回 stub 版本号: {msg}");
        });

        let con_id: &'static str = Box::leak(format!("ssh-con-{host_alias}").into_boxed_str());
        click(&mut vcx, con_id);
        for _ in 0..60 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            });
            settle(&mut vcx);
            let has_sess = rt.block_on(async {
                !services::connect::list_remote_sessions(&rt.agent)
                    .await
                    .is_empty()
            });
            let ui_has_sess = vcx.read(|cx| !remote_ent.read(cx).sessions.is_empty());
            if has_sess && ui_has_sess {
                break;
            }
        }
        let sessions = rt.block_on(services::connect::list_remote_sessions(&rt.agent));
        assert_eq!(sessions.len(), 1, "连接后应登记 1 条活跃 SSH 远程会话");
        let rsid = sessions[0].sid.clone();

        let bind_id: &'static str = Box::leak(format!("rs-bind-{rsid}").into_boxed_str());
        click(&mut vcx, bind_id);
        for _ in 0..60 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            });
            settle(&mut vcx);
            let fg = rt.block_on(services::connect::list_remote_sessions(&rt.agent));
            let ui_fg = vcx.read(|cx| {
                remote_ent
                    .read(cx)
                    .sessions
                    .first()
                    .is_some_and(|s| s.is_foreground)
            });
            if fg.first().is_some_and(|s| s.is_foreground) && ui_fg {
                break;
            }
        }
        assert!(
            rt.block_on(services::connect::list_remote_sessions(&rt.agent))
                .first()
                .is_some_and(|s| s.is_foreground),
            "点击设为前台后远程会话应标记 is_foreground"
        );

        let nav_ent = vcx.update(|_, cx| NavController::entity(cx));
        let chat_id: &'static str = Box::leak(format!("rs-chat-{rsid}").into_boxed_str());
        click(&mut vcx, chat_id);
        for _ in 0..60 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            });
            settle(&mut vcx);
            let done = vcx.read(|cx| {
                let nav = nav_ent.read(cx);
                nav.route == NavRoute::Chat
                    && nav.active_session_id.as_deref() == Some(rsid.as_str())
            });
            if done {
                break;
            }
        }
        vcx.read(|cx| {
            let nav = nav_ent.read(cx);
            assert_eq!(nav.route, NavRoute::Chat, "点击打开对话应切换至 Chat 视图");
            assert_eq!(
                nav.active_session_id.as_deref(),
                Some(rsid.as_str()),
                "点击打开对话应激活远程会话 ID"
            );
            let settings_open = cx
                .try_global::<crate::stores::ShellUiHandle>()
                .is_some_and(|h| h.0.read(cx).settings_open);
            assert!(!settings_open, "打开远程对话后设置弹层应处于关闭态");
        });
        vcx.update(|_, cx| NavController::navigate(NavRoute::Remote, cx));
        settle(&mut vcx);

        let disc_id: &'static str = Box::leak(format!("rs-disc-{rsid}").into_boxed_str());
        click(&mut vcx, disc_id);
        for _ in 0..60 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            });
            settle(&mut vcx);
            let empty = rt
                .block_on(services::connect::list_remote_sessions(&rt.agent))
                .is_empty();
            let ui_empty = vcx.read(|cx| remote_ent.read(cx).sessions.is_empty());
            if empty && ui_empty {
                break;
            }
        }
        assert!(
            rt.block_on(services::connect::list_remote_sessions(&rt.agent))
                .is_empty(),
            "断开后应清理活跃远程会话"
        );
    }

    let rm_id: &'static str = Box::leak(format!("ssh-rm-{host_alias}").into_boxed_str());
    click(&mut vcx, rm_id);
    for _ in 0..60 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if !rt
            .block_on(services::connect::list_remote_hosts(&rt.agent))
            .unwrap_or_default()
            .iter()
            .any(|h| h.name == host_alias)
        {
            break;
        }
    }
    assert!(
        !rt.block_on(services::connect::list_remote_hosts(&rt.agent))
            .unwrap_or_default()
            .iter()
            .any(|h| h.name == host_alias),
        "删除后主机注册表应移除目标条目"
    );

    super::remote_resume_tests::verify_mismatch_and_disconnect_resume(&mut vcx, &rt, &shell);
}
