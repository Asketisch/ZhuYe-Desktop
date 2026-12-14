//! 持久化记忆条目与只读会话笔记的宿主异步加载与增删改操作。

use std::collections::HashMap;

use gpui_kit::{Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::memory::{AddMemoryOptions, MemoryEntry};
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::knowledge::memory_page::MemoryPageView;
use crate::ui::primitives::tr;

impl MemoryPageView {
    /// 异步刷新记忆条目列表与可浏览的会话笔记索引。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let (mem_res, stats_res) = host
                .spawn_agent(|agent| async move {
                    let entries = services::memory::list_memory(&agent, None).await;
                    let stats = services::memory::list_memory_stats(&agent);
                    (entries, stats)
                })
                .await
                .map_or_else(
                    |e| (Err(e.to_string()), Ok(Vec::new())),
                    |(entries, stats)| (Ok(entries), stats),
                );
            let notes_res = cx
                .background_executor()
                .spawn(async move { services::notes::list_note_sessions() })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.loaded = true;
                match mem_res {
                    Ok(Ok(list)) => {
                        this.entries = list;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e),
                }
                if let Ok(stats) = stats_res {
                    let mut map = HashMap::new();
                    for s in stats {
                        map.insert((s.scope.to_string(), s.key.clone()), s);
                    }
                    this.entry_stats = map;
                }
                if let Ok(ns) = notes_res {
                    this.note_sessions = ns;
                }
                // 偏好列表随页一并加载(轻量文件读),页签计数保持最新。
                this.load_preferences(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 加载指定会话 ID 关联的只读笔记列表。
    pub(in crate::ui::knowledge) fn load_session_notes(
        &mut self,
        sid: String,
        cx: &mut Context<Self>,
    ) {
        let Ok(tid) = ThreadId::parse_str(&sid) else {
            return;
        };
        self.selected_note_sid = Some(sid);
        match services::notes::list_session_notes(&tid) {
            Ok(list) => self.notes = list,
            Err(e) => self.error = Some(e.msg),
        }
        cx.notify();
    }

    /// 提交新增记忆表单到 user 或 project 作用域。
    pub(in crate::ui::knowledge) fn add_memory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.new_key.read(cx).value().trim().to_string();
        let val = self.new_val.read(cx).value().to_string();
        if key.is_empty() || val.trim().is_empty() || self.busy {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let scope = if self.new_scope_user {
            "user"
        } else {
            "project"
        }
        .to_string();
        self.busy = true;
        self.new_key.update(cx, |i, cx| i.set_value("", window, cx));
        self.new_val.update(cx, |i, cx| i.set_value("", window, cx));
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::memory::add_memory(
                        &agent,
                        scope,
                        key,
                        val,
                        AddMemoryOptions::default(),
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.show_add = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 保存对已有记忆条目的行内编辑内容并提示成功。
    pub(in crate::ui::knowledge) fn save_edit(
        &mut self,
        entry: MemoryEntry,
        cx: &mut Context<Self>,
    ) {
        let next_val = self.edit_val.read(cx).value().to_string();
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let whole = entry.whole_document.unwrap_or(false);
        let scope = entry.scope.clone();
        let key = entry.key.clone();
        let expected = Some(entry.value.clone());
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::memory::add_memory(
                        &agent,
                        scope,
                        key,
                        next_val,
                        AddMemoryOptions {
                            replace_document: whole,
                            create_only: false,
                            expected_context: None,
                            expected_value: expected,
                        },
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.editing_key = None;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            let msg = tr("common.saved", cx);
                            s.push_toast(ToastKind::Success, msg, cx);
                        });
                    }
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 删除指定记忆条目并刷新列表。
    pub(in crate::ui::knowledge) fn delete_entry(
        &mut self,
        entry: MemoryEntry,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let whole = entry.whole_document.unwrap_or(false);
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::memory::remove_memory(
                        &agent,
                        entry.scope,
                        entry.key,
                        whole,
                        None,
                        Some(entry.value),
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
