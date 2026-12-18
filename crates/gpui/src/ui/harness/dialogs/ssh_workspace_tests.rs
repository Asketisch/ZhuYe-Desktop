//! 添加工作区 SSH 入口（侧栏 `+` 菜单 / 工作区 `⋯` 菜单 / Composer 工作区选择器）与弹窗建连端到端测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::workspaces::WorkspaceInfo;
use zhuye_protocol::{SessionInfo, ThreadId};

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
        .unwrap_or_else(|| panic!("应存在控件 `{id}`"))
        .center();
    vcx.simulate_mouse_move(pt, None, Modifiers::default());
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

struct SshWsTestGuard {
    prev_ssh: Option<std::ffi::OsString>,
    prev_kh: Option<std::ffi::OsString>,
    host_name: String,
    rt: HostRuntime,
}

impl Drop for SshWsTestGuard {
    fn drop(&mut self) {
        for s in self
            .rt
            .block_on(services::connect::list_remote_sessions(&self.rt.agent))
        {
            if s.host == self.host_name {
                let _ = self
                    .rt
                    .block_on(services::connect::remote_disconnect(&self.rt.agent, &s.sid));
            }
        }
        services::connect::clear_foreground_remote(&self.rt.agent);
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

#[gpui_kit::test]
async fn workspace_add_menu_and_picker_expose_ssh_and_connect_end_to_end(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(960.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    settle(&mut vcx);

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _env_permit = rt
        .block_on(crate::ui::tests::REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire remote test env semaphore");
    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());

    // 注入合成工作区与会话，确保侧栏展示 `⋯` 菜单且不污染用户真实 workspaces.json。
    let fake_ws = "/nonexistent/ssh-ws-entry-check".to_string();
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.refresh_seq = sb.refresh_seq.wrapping_add(1);
            sb.loading = false;
            sb.workspaces = vec![WorkspaceInfo {
                path: fake_ws.clone(),
                label: "demo".into(),
                last_used: 100,
                session_count: 1,
                hidden: false,
                remote_host: None,
            }];
            sb.sessions = vec![SessionInfo {
                session_id: ThreadId::new(),
                model: "openai/gpt-4o".into(),
                started_at: chrono::Utc::now(),
                message_count: 1,
                title: Some("seed-sess".into()),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_usd: None,
                workspace: Some(fake_ws.clone()),
                parent_session_id: None,
            }];
            cx.notify();
        });
    });
    settle(&mut vcx);

    // 1. 侧栏 `+` 按钮展开「打开本地文件夹」+「连接 SSH 远程工作区」菜单，并可拉起 SSH 弹窗
    click(&mut vcx, "sb-ws-add");
    assert!(
        vcx.debug_bounds("sb-ws-add-menu").is_some(),
        "点击 sb-ws-add 后应弹出工作区类型菜单"
    );
    assert!(vcx.debug_bounds("sb-ws-add-local").is_some());
    assert!(vcx.debug_bounds("sb-ws-add-ssh").is_some());
    click(&mut vcx, "sb-ws-add-ssh");
    assert!(
        vcx.debug_bounds("ssh-ws-dlg-root").is_some(),
        "从侧栏 `+` 选择 SSH 后应打开 SSH 远程工作区建连弹窗"
    );
    click(&mut vcx, "ssh-ws-cancel-btn");
    assert!(vcx.debug_bounds("ssh-ws-dlg-root").is_none());

    // 2. 工作区组右侧 `⋯` 菜单同样暴露 SSH 远程工作区入口
    let more_sel: &'static str = Box::leak(format!("sb-ws-more-{fake_ws}").into_boxed_str());
    click(&mut vcx, more_sel);
    assert!(
        vcx.debug_bounds("sb-ws-act-ssh").is_some(),
        "工作区上下文菜单应包含 SSH 远程工作区入口"
    );
    click(&mut vcx, more_sel);

    // 3. 准备隔离 SSH 主机与 stub 脚本，从 Composer 工作区选择器 `ws-__ssh_remote__` 一键建连
    let host_alias = format!(
        "ssh-ws-e2e-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );
    let _guard = SshWsTestGuard {
        prev_ssh: std::env::var_os("ZHUYE_REMOTE_SSH_BIN"),
        prev_kh: std::env::var_os("ZHUYE_REMOTE_KNOWN_HOSTS"),
        host_name: host_alias.clone(),
        rt: rt.clone(),
    };
    let tmp_dir = tempfile::tempdir().expect("temp dir");
    let kh_file = tmp_dir.path().join("known_hosts");

    let sid = ThreadId::parse_str("33333333-3333-4333-8333-333333333333").expect("uuid");
    let init_ev = zhuye_protocol::Event::new(
        "",
        zhuye_protocol::EventMsg::SessionConfigured(zhuye_protocol::item::SessionConfiguredEvent {
            session_id: sid,
            model: "stub/ssh-ws".into(),
            provider: "stub".into(),
            approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
            sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
            context_window_size: None,
            protocol_version: 0,
            capabilities: Vec::new(),
        }),
    );
    let init_json = serde_json::to_string(&init_ev).expect("serialize init event");

    let sub_ver = services::connect::upstream_submodule_version();
    #[cfg(unix)]
    let ssh_stub = {
        use std::os::unix::fs::PermissionsExt;
        let ssh_stub = tmp_dir.path().join("ssh");
        let keyscan_stub = tmp_dir.path().join("ssh-keyscan");
        let keygen_stub = tmp_dir.path().join("ssh-keygen");
        let script = format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *__ZHUYE_PWD__*)\n\
                 case \"$cmd\" in\n\
                   */srv/ssh-ws-demo/api*)\n\
                     printf '__ZHUYE_PWD__\\t/srv/ssh-ws-demo/api\\n'\n\
                     printf '__ZHUYE_DIR__\\tsrc\\t/srv/ssh-ws-demo/api/src\\n'\n\
                     ;;\n\
                   *)\n\
                     printf '__ZHUYE_PWD__\\t/srv/ssh-ws-demo\\n'\n\
                     printf '__ZHUYE_DIR__\\tapi\\t/srv/ssh-ws-demo/api\\n'\n\
                     printf '__ZHUYE_DIR__\\tweb\\t/srv/ssh-ws-demo/web\\n'\n\
                     ;;\n\
                 esac\n\
                 exit 0 ;;\n\
               *--version*) echo 'zhuye {sub_ver}'; exit 0 ;;\n\
               *pwd*) echo '/srv/ssh-ws-demo'; exit 0 ;;\n\
               *serve*) printf '%s\\n' '{init_json}'; sleep 5; exit 0 ;;\n\
               *) cat >/dev/null 2>&1 || true; exit 0 ;;\n\
             esac\n"
        );
        std::fs::write(&ssh_stub, script).expect("write ssh stub");
        std::fs::write(
            &keyscan_stub,
            "#!/bin/sh\necho '[ssh-ws.remote.local]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubSshWsKey01'\n",
        )
        .expect("write keyscan stub");
        std::fs::write(
            &keygen_stub,
            "#!/bin/sh\n\
             if [ \"$1\" = \"-F\" ]; then\n\
               shift; entry=\"$1\"; shift; file=\"\"; [ \"$1\" = \"-f\" ] && file=\"$2\"\n\
               [ -n \"$file\" ] && grep -F \"$entry\" \"$file\" 2>/dev/null && exit 0 || exit 1\n\
             fi\n\
             echo '256 SHA256:StubSshWsFp01 [ssh-ws.remote.local]:2222 (ED25519)'\n",
        )
        .expect("write keygen stub");
        for p in [&ssh_stub, &keyscan_stub, &keygen_stub] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))
                .expect("chmod stub");
        }
        ssh_stub
    };

    #[cfg(windows)]
    let ssh_stub = {
        let ps1 = tmp_dir.path().join("ssh_stub.ps1");
        let cmd_wrap = tmp_dir.path().join("ssh.cmd");
        let ps_body = format!(
            "$cmd = $args -join ' '\n\
             if ($cmd -like '*__ZHUYE_PWD__*') {{\n\
               if ($cmd -like '*/srv/ssh-ws-demo/api*') {{\n\
                 Write-Output \"__ZHUYE_PWD__`t/srv/ssh-ws-demo/api\"\n\
                 Write-Output \"__ZHUYE_DIR__`tsrc`t/srv/ssh-ws-demo/api/src\"\n\
               }} else {{\n\
                 Write-Output \"__ZHUYE_PWD__`t/srv/ssh-ws-demo\"\n\
                 Write-Output \"__ZHUYE_DIR__`tapi`t/srv/ssh-ws-demo/api\"\n\
                 Write-Output \"__ZHUYE_DIR__`tweb`t/srv/ssh-ws-demo/web\"\n\
               }}\n\
               exit 0\n\
             }}\n\
             if ($cmd -like '*--version*') {{ Write-Output 'zhuye {sub_ver}'; exit 0 }}\n\
             if ($cmd -like '*pwd*') {{ Write-Output '/srv/ssh-ws-demo'; exit 0 }}\n\
             if ($cmd -like '*serve*') {{ Write-Output '{init}'; Start-Sleep -Seconds 5; exit 0 }}\n\
             exit 0\n",
            init = init_json.replace('\'', "''"),
            sub_ver = sub_ver,
        );
        std::fs::write(&ps1, ps_body).expect("write win ps1");
        std::fs::write(
            &cmd_wrap,
            "@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0ssh_stub.ps1\" %*\r\n",
        )
        .expect("write win cmd");
        cmd_wrap
    };

    rt.block_on(services::connect::save_remote_host_options(
        &rt.agent,
        host_alias.clone(),
        "ssh-ws.remote.local".into(),
        Some(2222),
        Some("dev".into()),
        None,
        false,
        Some("/srv/ssh-ws-demo".into()),
        None,
    ))
    .expect("save remote host");

    unsafe {
        std::env::set_var("ZHUYE_REMOTE_SSH_BIN", &ssh_stub);
        std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", &kh_file);
    }

    click(&mut vcx, "top-ws-pill");
    assert!(
        vcx.debug_bounds("ws-__ssh_remote__").is_some(),
        "Composer 工作区选择器应包含 SSH 远程工作区入口"
    );
    click(&mut vcx, "ws-__ssh_remote__");

    let host_row_sel: &'static str =
        Box::leak(format!("ssh-ws-host-{host_alias}").into_boxed_str());
    // 修复原因/依据：并发全量 UI 测试下 current_thread Tokio 与 ssh 子进程调度受压，放宽轮询上限至 >=4.5s/6s 并提前退出。
    for _ in 0..200 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if vcx.debug_bounds(host_row_sel).is_some() {
            break;
        }
    }
    assert!(
        vcx.debug_bounds(host_row_sel).is_some(),
        "SSH 弹窗应列出已保存主机"
    );
    click(&mut vcx, "ssh-ws-connect-btn");

    // 首次建连应弹出 known_hosts 指纹确认，信任后进入第二步远端目录浏览器
    for _ in 0..400 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(&mut vcx);
        if vcx.debug_bounds("kh-trust").is_some()
            || vcx.debug_bounds("ssh-ws-dir-browser").is_some()
        {
            break;
        }
    }
    if vcx.debug_bounds("kh-trust").is_some() {
        click(&mut vcx, "kh-trust");
    }

    for _ in 0..400 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(&mut vcx);
        if vcx.debug_bounds("ssh-ws-dir-browser").is_some() {
            break;
        }
    }
    assert!(
        vcx.debug_bounds("ssh-ws-dir-browser").is_some(),
        "SSH 主机验证通过后应进入远端目录选择步骤"
    );
    assert!(
        vcx.debug_bounds("ssh-ws-dlg-root").is_some(),
        "目录选择阶段建连弹窗应保持打开"
    );
    assert!(vcx.debug_bounds("ssh-ws-dir-0").is_some());
    assert!(vcx.debug_bounds("ssh-ws-dir-1").is_some());
    assert!(vcx.debug_bounds("ssh-ws-dir-enter-0").is_some());

    // 4. 在目录浏览器中进入 `/srv/ssh-ws-demo/api` 并选中作为工作区打开
    click(&mut vcx, "ssh-ws-dir-enter-0");
    for _ in 0..300 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(&mut vcx);
        if vcx.debug_bounds("ssh-ws-dir-1").is_none() && vcx.debug_bounds("ssh-ws-dir-0").is_some()
        {
            break;
        }
    }
    assert!(
        vcx.debug_bounds("ssh-ws-dir-1").is_none(),
        "进入子目录 /srv/ssh-ws-demo/api 后应刷新为仅包含 src 的列表"
    );
    click(&mut vcx, "ssh-ws-connect-btn");

    for _ in 0..300 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        });
        settle(&mut vcx);
        if rt.agent.is_foreground_remote() && vcx.debug_bounds("ssh-ws-dlg-root").is_none() {
            break;
        }
    }

    assert!(
        rt.agent.is_foreground_remote(),
        "确认选择远端目录后应成功建立 SSH 会话并绑定为前台远程会话"
    );
    assert_eq!(
        rt.agent.foreground_remote_workspace(),
        Some((host_alias.clone(), "/srv/ssh-ws-demo/api".to_string())),
        "前台远程工作区应精确匹配用户选定的远端目录"
    );
    assert!(
        vcx.debug_bounds("ssh-ws-dlg-root").is_none(),
        "SSH 建连成功后应自动关闭弹窗"
    );
    vcx.update(|_, cx| {
        let nav = NavController::entity(cx);
        assert_eq!(
            nav.read(cx).route,
            NavRoute::Chat,
            "SSH 远程工作区建连后应切换进入对话路由"
        );
        assert_eq!(
            crate::ui::workspace_tokens::active_workspace_name(cx),
            Some(format!("api ({host_alias})")),
            "工作区展示标识应反映所选远端目录名与主机"
        );
    });

    // 5. 展开底部终端，应启动位于 `/srv/ssh-ws-demo/api` 的 SSH 远端 PTY，切回本地目录应自动重开本地 PTY
    vcx.update(|_, cx| crate::ui::ShellActions::open_term(cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("zhuye-bottom-dock").is_some(),
        "展开终端后底部终端栏应可见"
    );
    let bottom_dock = vcx.read(|cx| shell.read(cx).bottom_dock.clone());
    let expected_remote = crate::ui::harness::bottom_dock::TerminalTarget::Remote {
        host: host_alias.clone(),
        cwd: "/srv/ssh-ws-demo/api".to_string(),
    };
    let targets = vcx.read(|cx| bottom_dock.read(cx).tab_targets());
    assert!(
        targets.iter().any(|(_, t)| t == &expected_remote),
        "远程工作区打开终端时应锚定到所选 SSH 目录: actual={targets:?}"
    );

    let local_ws = tmp_dir.path().join("local-ws");
    std::fs::create_dir_all(&local_ws).expect("create local ws");
    let local_ws_str = local_ws.to_string_lossy().into_owned();
    rt.block_on(async {
        services::workspaces::set_workspace(&rt.agent, local_ws_str, None)
            .await
            .expect("switch back local");
    });
    vcx.update(|_, cx| NavController::notify_workspace_changed(cx));
    settle(&mut vcx);
    assert!(
        rt.agent.foreground_remote_workspace().is_none(),
        "切换回本地工作区后应清空前台远程工作区标记"
    );
    let expected_local = crate::ui::harness::bottom_dock::TerminalTarget::Local(local_ws);
    let local_targets = vcx.read(|cx| bottom_dock.read(cx).tab_targets());
    assert!(
        local_targets.iter().any(|(_, t)| t == &expected_local),
        "切换回本地工作区后底部终端应自动开启对应本地目录页签: actual={local_targets:?}"
    );
}
