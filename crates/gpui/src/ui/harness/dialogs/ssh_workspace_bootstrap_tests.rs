//! SSH 远程工作区弹窗在远端缺失 `zhuye` 时提示并自动通过 `gh-proxy.com` bootstrap 建连的端到端测试。

#[cfg(unix)]
mod unix_tests {
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
    use zhuye_desktop_host::services;
    use zhuye_protocol::ThreadId;

    use crate::app::HostRuntime;
    use crate::i18n::{I18nState, Locale};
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

    struct EnvGuard {
        prev_ssh: Option<std::ffi::OsString>,
        prev_kh: Option<std::ffi::OsString>,
        host_name: String,
        rt: HostRuntime,
    }

    impl Drop for EnvGuard {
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
    async fn ssh_workspace_dialog_shows_missing_cli_notice_and_auto_bootstraps(
        cx: &mut TestAppContext,
    ) {
        use std::os::unix::fs::PermissionsExt;

        let _shell = boot_ui_harness(cx);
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

        let host_alias = format!(
            "ssh-ws-boot-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        );
        let _guard = EnvGuard {
            prev_ssh: std::env::var_os("ZHUYE_REMOTE_SSH_BIN"),
            prev_kh: std::env::var_os("ZHUYE_REMOTE_KNOWN_HOSTS"),
            host_name: host_alias.clone(),
            rt: rt.clone(),
        };

        let tmp = tempfile::tempdir().expect("temp dir");
        let kh_file = tmp.path().join("known_hosts");
        std::fs::write(
            &kh_file,
            "[spark.remote.local]:22 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubSparkKey001\n",
        )
        .expect("seed known_hosts");
        let installed_flag = tmp.path().join("zhuye_installed");
        let saw_gh_proxy_flag = tmp.path().join("saw_gh_proxy");

        let sid = ThreadId::parse_str("55555555-5555-4555-8555-555555555555").expect("uuid");
        let init_ev = zhuye_protocol::Event::new(
            "",
            zhuye_protocol::EventMsg::SessionConfigured(
                zhuye_protocol::item::SessionConfiguredEvent {
                    session_id: sid,
                    model: "stub/spark".into(),
                    provider: "stub".into(),
                    approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                    sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                    context_window_size: None,
                    protocol_version: 0,
                    capabilities: Vec::new(),
                },
            ),
        );
        let init_json = serde_json::to_string(&init_ev).expect("serialize init");

        let ssh_stub = tmp.path().join("ssh");
        let keyscan_stub = tmp.path().join("ssh-keyscan");
        let keygen_stub = tmp.path().join("ssh-keygen");
        std::fs::write(
            &keyscan_stub,
            "#!/bin/sh\necho 'spark.remote.local ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubSparkKey001'\n",
        )
        .unwrap();
        std::fs::write(
            &keygen_stub,
            "#!/bin/sh\n\
             if [ \"$1\" = \"-F\" ]; then\n\
               shift; entry=\"$1\"; shift; file=\"\"; [ \"$1\" = \"-f\" ] && file=\"$2\"\n\
               [ -n \"$file\" ] && grep -F \"$entry\" \"$file\" 2>/dev/null && exit 0 || exit 1\n\
             fi\n\
             echo '256 SHA256:StubSparkFp01 spark.remote.local (ED25519)'\n",
        )
        .unwrap();
        std::fs::write(
            &ssh_stub,
            format!(
                "#!/bin/sh\n\
                 cmd=\"$*\"\n\
                 case \"$cmd\" in\n\
                   *__ZHUYE_PWD__*)\n\
                     printf '__ZHUYE_PWD__\\t/home/spark-ai/Code\\n'\n\
                     printf '__ZHUYE_DIR__\\tproject\\t/home/spark-ai/Code/project\\n'\n\
                     printf '__ZHUYE_CLI__\\t0\\n'\n\
                     printf '__ZHUYE_SYS__\\tLinux\\taarch64\\n'\n\
                     exit 0 ;;\n\
                   *'exec sh'*)\n\
                     payload=$(cat)\n\
                     case \"$payload\" in *gh-proxy.com*) touch '{proxy_flag}' ;; esac\n\
                     touch '{inst_flag}'\n\
                     echo 'zhuye 0.1.27'\n\
                     exit 0 ;;\n\
                   *serve*)\n\
                     if [ ! -f '{inst_flag}' ]; then\n\
                       echo 'sh: 1: exec: zhuye: not found' >&2\n\
                       exit 127\n\
                     fi\n\
                     printf '%s\\n' '{init_json}'\n\
                     sleep 5\n\
                     exit 0 ;;\n\
                   *) exit 0 ;;\n\
                 esac\n",
                proxy_flag = saw_gh_proxy_flag.display(),
                inst_flag = installed_flag.display(),
            ),
        )
        .unwrap();
        for p in [&ssh_stub, &keyscan_stub, &keygen_stub] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        rt.block_on(services::connect::save_remote_host_options(
            &rt.agent,
            host_alias.clone(),
            "spark.remote.local".into(),
            Some(22),
            Some("spark-ai".into()),
            None,
            false,
            Some("/home/spark-ai/Code".into()),
            None,
        ))
        .expect("save host");

        unsafe {
            std::env::set_var("ZHUYE_REMOTE_SSH_BIN", &ssh_stub);
            std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", &kh_file);
        }

        click(&mut vcx, "top-ws-pill");
        click(&mut vcx, "ws-__ssh_remote__");
        let host_row_sel: &'static str =
            Box::leak(format!("ssh-ws-host-{host_alias}").into_boxed_str());
        // 修复原因/依据：全量并发跑 `-p gpui --lib` 时 current_thread Tokio 调度受 CPU 争抢影响，放宽轮询上限至 200/400 tick（6s），就绪即提前跳出。
        for _ in 0..200 {
            rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
            settle(&mut vcx);
            if vcx.debug_bounds(host_row_sel).is_some() {
                break;
            }
        }
        click(&mut vcx, "ssh-ws-connect-btn");

        for _ in 0..400 {
            rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
            settle(&mut vcx);
            if vcx.debug_bounds("ssh-ws-dir-browser").is_some() {
                break;
            }
        }
        assert!(
            vcx.debug_bounds("ssh-ws-dir-browser").is_some(),
            "应已进入 SSH 目录选择页"
        );
        assert!(
            vcx.debug_bounds("ssh-ws-cli-notice").is_some(),
            "远端返回 __ZHUYE_CLI__=0 时，目录选择页应显示自动经 gh-proxy.com 安装的提示横幅"
        );

        click(&mut vcx, "ssh-ws-connect-btn");
        for _ in 0..400 {
            rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
            settle(&mut vcx);
            if rt.agent.is_foreground_remote() && vcx.debug_bounds("ssh-ws-dlg-root").is_none() {
                break;
            }
        }

        assert!(installed_flag.exists(), "应自动触发远端 bootstrap 安装");
        assert!(
            saw_gh_proxy_flag.exists(),
            "安装脚本应默认优先通过 gh-proxy.com 加速下载"
        );
        assert!(
            rt.agent.is_foreground_remote(),
            "自动安装成功后应无缝继续握手并绑定为前台远程会话"
        );
        assert_eq!(
            rt.agent.foreground_remote_workspace(),
            Some((host_alias, "/home/spark-ai/Code".to_string()))
        );
    }
}
