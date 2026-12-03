//! 原生系统文件/目录选择弹窗、保存对话框与路径揭示封装。

use std::path::PathBuf;

use gpui_kit::{App, PathPromptOptions, SharedString};

/// 弹出原生目录选择器，取消时返回 `None`。
pub fn pick_directory(
    prompt: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::Task<Option<PathBuf>> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.background_executor().spawn(async move {
        match rx.await {
            Ok(Ok(Some(mut paths))) => paths.pop(),
            _ => None,
        }
    })
}

/// 弹出原生文件选择器，支持单选或多选；取消时返回空列表。
pub fn pick_files(
    multiple: bool,
    prompt: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::Task<Vec<PathBuf>> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple,
        prompt: Some(prompt.into()),
    });
    cx.background_executor().spawn(async move {
        match rx.await {
            Ok(Ok(Some(paths))) => paths,
            _ => Vec::new(),
        }
    })
}

/// 弹出原生保存路径选择框。
pub fn pick_save_path(
    directory: PathBuf,
    suggested_name: Option<String>,
    cx: &App,
) -> gpui_kit::Task<Option<PathBuf>> {
    let rx = cx.prompt_for_new_path(&directory, suggested_name.as_deref());
    cx.background_executor().spawn(async move {
        match rx.await {
            Ok(Ok(path)) => path,
            _ => None,
        }
    })
}
