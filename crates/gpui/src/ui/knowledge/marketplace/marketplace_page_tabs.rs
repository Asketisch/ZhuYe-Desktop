//! `MarketplacePageView` 「Plugins」与「Marketplaces」标签页组装渲染，维持主文件 <= 500 行。

use std::rc::Rc;

use gpui_kit::{Context, ParentElement as _, Styled, div, prelude::FluentBuilder as _, px};
use zhuye_desktop_host::services::plugins::AddMarketplaceKind;

use crate::stores::browser_store;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::knowledge::browser_runtime_card::render_browser_runtime_card;
use crate::ui::knowledge::extensions::plugin_wasm_card::{
    PluginWasmHandlers, render_plugin_wasm_card,
};
use crate::ui::knowledge::marketplace_candidates::render_plugin_ui_hints_card;
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::knowledge::marketplace_tab::{
    MarketplaceTabHandlers, MarketplaceTabState, render_marketplace_tab,
};
use crate::ui::knowledge::playwright_cli_card::{
    PlaywrightCliCardHandlers, render_playwright_cli_card,
};
use crate::ui::knowledge::plugin_profile_card::render_plugin_profile_card;
use crate::ui::knowledge::plugins_tab::{PluginsTabHandlers, render_plugins_tab};
use crate::ui::knowledge::release_plugins_card::{
    ReleasePluginsHandlers, render_release_plugins_card,
};
use crate::ui::knowledge::remote_connect_card::{
    RemoteConnectCardHandlers, render_remote_connect_card,
};

impl MarketplacePageView {
    /// 组装「Plugins」页签内容：官方二进制发布下载 + 内嵌浏览器扩展 + 内置/本地插件列表 + UI 提示卡。
    pub(in crate::ui::knowledge) fn render_plugins_section_tab(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let (w1, w2, w3, w4, w5, w6, w7, w8, w9) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let (wp1, wp2, wp3) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let (wrc1, wrc2, wrc3, wrc4, wrc5, wrc6) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let wp_prof = cx.entity().downgrade();
        let (ww_exp, ww_mode, ww_kv, ww_save) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let (wr1, wr2, wr4, wr5, wr6) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );

        let cef_live = browser_store(cx)
            .map(|s| s.cef_runtime().clone())
            .filter(|c| c.installed || c.message.is_some())
            .unwrap_or_else(|| self.cef_runtime.clone());
        let mut pw_live = browser_store(cx)
            .map(|s| s.workbench().playwright_cli.clone())
            .filter(|p| p.busy || p.cli_installed || p.message.is_some())
            .unwrap_or_else(|| self.pw_status.clone());
        if pw_live.node_version.is_none() {
            pw_live.node_version = self.pw_status.node_version.clone();
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(render_release_plugins_card(
                &self.release_state,
                self.mirror_mode,
                &self.browser_mirror_input,
                t,
                cx,
                ReleasePluginsHandlers {
                    on_refresh: Rc::new(move |_, cx| {
                        let _ = wr1.update(cx, |this, cx| this.refresh_official_plugins(cx));
                    }),
                    on_set_mirror_mode: Rc::new(move |mode, _, cx| {
                        let _ = wr2.update(cx, |this, cx| {
                            this.mirror_mode = mode;
                            this.persist_download_accel(cx);
                            cx.notify();
                        });
                    }),
                    on_install: Rc::new(move |name, asset, sha, tag, _, cx| {
                        let _ = wr4.update(cx, |this, cx| {
                            this.install_official_plugin(name, asset, sha, tag, cx);
                        });
                    }),
                    on_select_quant: Rc::new(move |quant, _, cx| {
                        let _ = wr5.update(cx, |this, cx| {
                            this.release_state.selected_lfm_quant = quant;
                            cx.notify();
                        });
                    }),
                    on_download_model: Rc::new(move |_, cx| {
                        let _ = wr6.update(cx, |this, cx| {
                            this.download_memory_distill_model(cx);
                        });
                    }),
                },
            ))
            .child(render_browser_runtime_card(&cef_live, t, cx))
            .child(render_playwright_cli_card(
                &pw_live,
                t,
                cx,
                PlaywrightCliCardHandlers {
                    on_install_cli: Rc::new(move |_, cx| {
                        let _ = wp1.update(cx, |this, cx| this.install_playwright_cli_ext(cx));
                    }),
                    on_install_browser: Rc::new(move |eng, _, cx| {
                        let _ = wp2.update(cx, |this, cx| {
                            this.install_playwright_browser_ext(eng, cx);
                        });
                    }),
                    on_uninstall: Rc::new(move |_, cx| {
                        let _ = wp3.update(cx, |this, cx| this.uninstall_playwright_cli_ext(cx));
                    }),
                },
            ))
            .child(render_remote_connect_card(
                &self.remote_connect,
                self.installing_remote_connect,
                t,
                cx,
                RemoteConnectCardHandlers {
                    on_install_release: Rc::new(move |_, cx| {
                        let _ = wrc1.update(cx, |this, cx| this.install_remote_connect_release(cx));
                    }),
                    on_install_local: Rc::new(move |_, cx| {
                        let _ =
                            wrc2.update(cx, |this, cx| this.install_remote_connect_local_ext(cx));
                    }),
                    on_toggle_enable: Rc::new(move |_, cx| {
                        let _ = wrc3.update(cx, |this, cx| this.toggle_remote_connect_ext(cx));
                    }),
                    on_configure: Rc::new(move |_, cx| {
                        let _ = wrc4.update(cx, |this, cx| this.open_remote_connect_config(cx));
                    }),
                    on_open_panel: Rc::new(move |_, cx| {
                        let _ = wrc5.update(cx, |this, cx| this.open_remote_connect_panel(cx));
                    }),
                    on_uninstall: Rc::new(move |_, cx| {
                        let _ = wrc6.update(cx, |this, cx| this.uninstall_remote_connect_ext(cx));
                    }),
                },
            ))
            .child(render_plugin_profile_card(
                self.plugin_profile,
                self.plugin_caps.as_ref(),
                &self.bundled_plugins,
                t,
                cx,
                Rc::new(move |next_profile, _, cx| {
                    let _ =
                        wp_prof.update(cx, |this, cx| this.set_plugin_profile(next_profile, cx));
                }),
            ))
            .child(render_plugin_wasm_card(
                &self.plugin_wasm,
                self.busy,
                t,
                cx,
                PluginWasmHandlers {
                    on_toggle_expand: Rc::new(move |w, cx| {
                        let _ = ww_exp.update(cx, |this, cx| {
                            this.plugin_wasm.expanded = !this.plugin_wasm.expanded;
                            if this.plugin_wasm.expanded {
                                let snap = this.plugin_wasm.saved_snapshot.clone();
                                this.plugin_wasm.apply_snapshot(snap, w, cx);
                            }
                            cx.notify();
                        });
                    }),
                    on_select_mode: Rc::new(move |mode, _, cx| {
                        let _ = ww_mode.update(cx, |this, cx| {
                            this.plugin_wasm.trust_mode = mode;
                            cx.notify();
                        });
                    }),
                    on_toggle_kv: Rc::new(move |next, _, cx| {
                        let _ = ww_kv.update(cx, |this, cx| {
                            this.plugin_wasm.persist_kv = next;
                            cx.notify();
                        });
                    }),
                    on_save: Rc::new(move |w, cx| {
                        let _ = ww_save.update(cx, |this, cx| this.save_plugin_wasm_policy(w, cx));
                    }),
                },
            ))
            .child(render_plugins_tab(
                &self.bundled_plugins,
                &self.plugins,
                &self.disk_plugin_configs,
                &self.expanded_plugin_cfg,
                &self.plugin_bool_drafts,
                &self.plugin_cfg_inputs,
                t,
                cx,
                PluginsTabHandlers {
                    on_install_local: Rc::new(move |_, cx| {
                        let _ = w1.update(cx, |this, cx| this.install_local_plugin(cx));
                    }),
                    on_install_archive: Rc::new(move |_, cx| {
                        let _ = w7.update(cx, |this, cx| this.install_local_archive_plugin(cx));
                    }),
                    on_rescan: Rc::new(move |_, cx| {
                        let _ = w8.update(cx, |this, cx| this.rescan_skills(cx));
                    }),
                    on_toggle: Rc::new(move |id, next, _, cx| {
                        let _ = w2.update(cx, |this, cx| this.toggle_plugin(id, next, cx));
                    }),
                    on_uninstall: Rc::new(move |id, sc, _, cx| {
                        let _ = w3.update(cx, |this, cx| this.uninstall_plugin(id, sc, cx));
                    }),
                    on_toggle_cfg: Rc::new(move |id, fields, w, cx| {
                        let _ = w4.update(cx, |this, cx| {
                            this.toggle_plugin_cfg_panel(id, fields, w, cx)
                        });
                    }),
                    on_toggle_bool_field: Rc::new(move |id, key, val, _, cx| {
                        let _ =
                            w5.update(cx, |this, cx| this.set_plugin_bool_field(id, key, val, cx));
                    }),
                    on_pick_config_path: Rc::new(move |id, key, is_dir, w, cx| {
                        let _ = w9.update(cx, |this, cx| {
                            this.pick_plugin_config_path(id, key, is_dir, w, cx);
                        });
                    }),
                    on_save_cfg: Rc::new(move |id, fields, _, cx| {
                        let _ = w6.update(cx, |this, cx| this.save_plugin_cfg(id, fields, cx));
                    }),
                },
            ))
            .when(!self.ui_hints.is_empty(), |box_el| {
                box_el.child(render_plugin_ui_hints_card(&self.ui_hints, t, cx))
            })
    }

    /// 组装「Marketplaces」页签（新增、移除、刷新、GitHub 主题发现与安装）。
    pub(in crate::ui::knowledge) fn render_marketplaces_section_tab(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let mkt_name = self.active_mkt.clone().unwrap_or_default();
        let (wk, wp, wa, wra, wd, wcd, wbr, wro, wrm, win) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        render_marketplace_tab(
            MarketplaceTabState {
                marketplaces: &self.marketplaces,
                mkt_plugins: &self.mkt_plugins,
                discovered: &self.discovered_mkts,
                active_mkt: &mkt_name,
                add_kind: self.mkt_add_kind,
                name_input: &self.mkt_add_name,
                target_input: &self.mkt_add_target,
            },
            t,
            cx,
            MarketplaceTabHandlers {
                on_select_kind: Rc::new(move |kind: AddMarketplaceKind, _, cx| {
                    let _ = wk.update(cx, |this, cx| {
                        this.mkt_add_kind = kind;
                        cx.notify();
                    });
                }),
                on_pick_dir: Box::new(move |w, cx| {
                    let _ = wp.update(cx, |this, cx| this.pick_marketplace_dir(w, cx));
                }),
                on_add: Box::new(move |_, cx| {
                    let _ = wa.update(cx, |this, cx| this.add_mkt(cx));
                }),
                on_refresh_all: Box::new(move |_, cx| {
                    let _ = wra.update(cx, |this, cx| this.refresh_mkt(None, cx));
                }),
                on_discover: Box::new(move |_, cx| {
                    let _ = wd.update(cx, |this, cx| this.discover_mkts(cx));
                }),
                on_connect_discovered: Rc::new(move |repo, _, cx| {
                    let _ = wcd.update(cx, |this, cx| this.connect_discovered_mkt(repo, cx));
                }),
                on_browse: Rc::new(move |mn, _, cx| {
                    let _ = wbr.update(cx, |this, cx| this.browse_mkt(mn, cx));
                }),
                on_refresh_one: Rc::new(move |mn, _, cx| {
                    let _ = wro.update(cx, |this, cx| this.refresh_mkt(Some(mn), cx));
                }),
                on_remove: Rc::new(move |mn, _, cx| {
                    let _ = wrm.update(cx, |this, cx| this.remove_mkt(mn, cx));
                }),
                on_install: Rc::new(move |mn, pn, _, cx| {
                    let _ = win.update(cx, |this, cx| this.install_from_mkt(mn, pn, cx));
                }),
            },
        )
    }
}
