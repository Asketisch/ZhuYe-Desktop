//! Composer 按会话键隔离的草稿读写、切会话同步与发送后清理辅助方法。

use gpui_kit::{App, Context, Window};

use crate::stores::preferences::NEW_SESSION_DRAFT_KEY;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::input::composer::ComposerView;
use crate::ui::input::composer_submit::set_textarea_value_at_end;
use crate::ui::nav::NavController;

impl ComposerView {
    /// 计算当前输入框归属的草稿键（优先已加载会话，其次导航选中会话，最后回落首页新建态键）。
    pub(crate) fn current_draft_key(&self, cx: &App) -> String {
        cx.try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state().loaded_session_id().map(str::to_owned))
            .or_else(|| NavController::try_active_session_id(cx))
            .unwrap_or_else(|| NEW_SESSION_DRAFT_KEY.to_string())
    }

    /// 持久化当前会话输入草稿（首页未建会话态由 `PreferencesStore` 仅保留在内存，不写盘）。
    pub(crate) fn persist_draft(&self, text: &str, cx: &App) {
        let key = self.current_draft_key(cx);
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.write_draft(&key, text);
        }
    }

    /// 切换会话或回到首页时将输入框严格同步为目标会话草稿（目标无草稿时必须清空）。
    pub(crate) fn sync_draft_on_session_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.current_draft_key(cx);
        if key == self.loaded_draft_key {
            return;
        }
        self.loaded_draft_key = key.clone();
        let saved = cx
            .try_global::<PreferencesStore>()
            .map(|prefs| prefs.read_draft(&key))
            .unwrap_or_default();
        let current = self.textarea.read(cx).value().to_string();
        if current != saved {
            self.slash_query = None;
            self.mention_query = None;
            self.edit_rewind_turn = None;
            self.textarea.update(cx, |st, cx| {
                if saved.is_empty() {
                    st.set_value("", window, cx);
                } else {
                    set_textarea_value_at_end(st, saved, window, cx);
                }
            });
        }
    }

    /// 按当前草稿键清空输入框与草稿（供取消编辑或测试直接调用）。
    pub(crate) fn clear_after_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.current_draft_key(cx);
        self.clear_after_send_for(&key, window, cx);
    }

    /// 清空输入框并移除提交前（及必要时当前）会话键的草稿，防止会话新建/切换后残留旧文字。
    pub(crate) fn clear_after_send_for(
        &mut self,
        draft_key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slash_query = None;
        self.mention_query = None;
        self.plus_open = false;
        self.textarea
            .update(cx, |st, cx| st.set_value("", window, cx));
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.write_draft(draft_key, "");
            let cur_key = self.current_draft_key(cx);
            if cur_key != draft_key {
                prefs.write_draft(&cur_key, "");
            }
        }
        cx.notify();
    }
}
