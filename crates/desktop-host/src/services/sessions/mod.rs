//! Session 列表、绑定、重命名、派生、删除、归档、回放、JSON 导出与全文搜索服务。

mod bind;
mod crud;
pub mod goal_sidecar;
pub mod import;
mod list;
mod name;
mod search;
mod sidecar;
mod title_commit;
mod titles;

#[cfg(test)]
mod crud_tests;
#[cfg(test)]
mod title_tests;

pub use crate::session_replay::{
    replay_session as replay_session_at, sessions_base as sessions_base_dir,
};
pub use bind::{
    BindSessionOutput, bind_session, bind_session_with_records, create_session, unbind_foreground,
};
pub use crud::{
    archive_session, delete_session, export_session_json, fork_session, replay_session_records,
    unarchive_session,
};
pub use goal_sidecar::{
    PersistedGoalRecord, load_recoverable_goal, paused_record, read_goal_sidecar,
    read_goal_sidecar_state, write_goal_sidecar,
};
pub use import::{
    discover_importable_sessions, discover_importable_sessions_scoped, import_sessions,
    inspect_import_paths,
};
pub(crate) use list::list_sessions_matching;
#[cfg(test)]
pub(crate) use list::list_sessions_matching_in_base;
pub use list::{list_archived_sessions, list_forked_session_ids, list_sessions};
pub use name::rename as rename_session;
pub use search::{SessionSearchHit, search_sessions};
pub use titles::generate_session_title;
