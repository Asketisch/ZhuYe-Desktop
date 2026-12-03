"""tools_ws 组场景：内建核心工具、多目录工作区/文件/上传/媒体处理、Git/Worktree/桌面 Shell。

- `tools_builtin_core`: write / read(含 UTF-8 字节分页) / edit / grep(含 BM25) / glob /
  echo / delete_file / ast / notebook_edit / tool_search / get_context_remaining /
  bash(>100KiB 自动溢出 `.zhuye/spill/` + `read` 读回);
- `workspace_files_and_media`: `zhuye_set_workspace_dirs` 多目录去重与附加目录可读性 +
  `zhuye_list_dir`/`read_file`/`write_file`/`search_files(bm25)` + 越界拒 +
  `zhuye_ingest_upload` 净化落盘 + 真实 PNG 处理(`zhuye_read_image_base64`/`image_process`/`list_media`) +
  内联图片输入 + `image_view` 工具;
- `git_worktree_and_shell`: `zhuye_git_*`（status/stage/unstage/diff/commit/log/branches/checkout）+
  `zhuye_*_worktree`（create/list/dirty-refuse/force-remove/prune）+
  `zhuye_run_shell` / `zhuye_list_shell_sessions` / `zhuye_kill_shell`。
"""

from __future__ import annotations

import base64
import json
import os
import re
import struct
import subprocess
import zlib

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _make_png_bytes(width: int = 4, height: int = 4, rgba: tuple[int, int, int, int] = (12, 120, 220, 255)) -> bytes:
    """用纯标准库生成合法 RGBA PNG 字节流，确保 image crate 真解码通过。"""

    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    row = b"\x00" + bytes(rgba) * width
    raw = row * height
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


# ── 1) tools_builtin_core ────────────────────────────────────────────────────


def _run_tools_builtin_core(cx: lib.DesktopCtx) -> None:
    def setup(ws: str) -> None:
        cx.write_file(ws, "code.rs", "pub fn alpha_probe() -> i32 { 42 }\n")
        cx.write_file(
            ws,
            "nb.ipynb",
            json.dumps(
                {
                    "cells": [
                        {
                            "cell_type": "code",
                            "execution_count": None,
                            "metadata": {},
                            "outputs": [],
                            "source": ["print(1)\n"],
                        }
                    ],
                    "metadata": {},
                    "nbformat": 4,
                    "nbformat_minor": 5,
                }
            ),
        )
        cx.write_file(ws, "paged.txt", "中😀文")

    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        if "SPILL_PHASE" in blob:
            spill_idx = max(
                (i for i, m in enumerate(msgs) if "SPILL_PHASE" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            spill_msgs = msgs[spill_idx:]
            spill_tools = [m for m in spill_msgs if m.get("role") == "tool"]
            spill_tools_blob = json.dumps(spill_tools, ensure_ascii=False)
            if len(spill_tools) == 0:
                return [
                    _tool(
                        "bash",
                        {"command": "python3 -c 'print((\"X\"*99 + \"\\n\")*980 + \"SPILL_TAIL_MARKER\\n\" + (\"X\"*99 + \"\\n\")*100)'"},
                    )
                ]
            if len(spill_tools) == 1:
                m = re.search(r"([^\s\"'\\]+\.zhuye/spill/[^\s\"'\]\\;；]+)", spill_tools_blob)
                if m:
                    spill_path = m.group(1).strip()
                    size = os.path.getsize(spill_path)
                    offset = max(0, size - 5200)
                    return [_tool("read", {"path": spill_path, "byte_offset": offset, "byte_limit": 2048})]
            return [_text("SPILL_PHASE_DONE: 溢出落盘与 read 读回完成。")]

        # 第 1 轮：串行覆盖各类核心内建工具
        if '"role": "tool"' not in blob:
            return [_tool("write", {"path": "work.txt", "content": "l1\nl2\nl3\n"})]

        tool_msgs = [item for item in msgs if item.get("role") == "tool"]
        step = len(tool_msgs)
        seq = [
            _tool("read", {"path": "work.txt"}),
            _tool("read", {"path": "nb.ipynb"}),
            _tool("read", {"path": "paged.txt", "byte_offset": 0, "byte_limit": 4}),
            _tool("edit", {"path": "work.txt", "old_string": "l2", "new_string": "l2-EDITED"}),
            _tool("grep", {"pattern": "l2-EDITED", "path": ".", "rank": "bm25", "max_results": 5}),
            _tool("glob", {"pattern": "*.txt"}),
            _tool("echo", {"text": "ECHO_CORE_99"}),
            _tool("ast", {"action": "list_languages"}),
            _tool("ast", {"action": "search", "path": "code.rs", "pattern": "text:alpha_probe"}),
            _tool("notebook_edit", {"action": "list", "path": "nb.ipynb"}),
            _tool(
                "notebook_edit",
                {"action": "insert", "path": "nb.ipynb", "index": 1, "cell_type": "code", "source": "print(2)\n"},
            ),
            _tool("tool_search", {"query": "grep"}),
            _tool("get_context_remaining", {}),
            _tool("delete_file", {"path": "work.txt"}),
        ]
        if step - 1 < len(seq):
            return [seq[step - 1]]
        return [_text("CORE_TOOLS_ALL_DONE")]

    env = cx.env(setup=setup, router_override=router if cx.gateway else None)
    app = cx.session(env)

    t1 = app.turn(
        "请在工作区完成：写入 work.txt、读取 paged.txt、编辑并 grep、用 echo 输出 CORE_TOOLS_ALL_DONE，完成后 delete_file 删除 work.txt。",
        timeout=cx.timeout(),
    )
    if cx.gateway:
        expected = {
            "write",
            "read",
            "edit",
            "grep",
            "glob",
            "echo",
            "ast",
            "notebook_edit",
            "tool_search",
            "get_context_remaining",
            "delete_file",
        }
        seen = set(t1.tool_names)
        missing = sorted(expected - seen)
        errors = [r for r in t1.tool_results() if r["is_error"]]
        cx.checks.add(
            "全套核心内建工具无报错调用完成",
            t1.completed and not missing and not errors and not cx.exists(env.ws, "work.txt"),
            f"missing={missing}, errors={errors[:2]}",
        )
    else:
        cx.checks.add(
            "真模型调用文件核心工具完成任务",
            t1.completed and len(t1.tool_names) >= 2 and not cx.exists(env.ws, "work.txt"),
            f"tools={t1.tool_names}, status={t1.status}",
        )

    # 第 2 轮：bash 大输出(>100KiB) 自动溢出到 <ws>/.zhuye/spill/ 并用 read 读回
    t_spill = app.turn(
        "SPILL_PHASE: 请用 bash 打印 120KB 以上文本并以 SPILL_TAIL_MARKER 结尾，再用 read 读取溢出文件的末尾。",
        timeout=cx.timeout(),
    )
    spill_dir = os.path.join(env.ws, ".zhuye", "spill")
    spill_files = os.listdir(spill_dir) if os.path.isdir(spill_dir) else []
    bash_calls = lib.tool_calls_by_name(t_spill, "bash")
    read_calls = lib.tool_calls_by_name(t_spill, "read")
    spill_sizes = [os.path.getsize(os.path.join(spill_dir, f)) for f in spill_files]
    spill_ok = (
        t_spill.completed
        and bool(spill_files)
        and any(sz > 100 * 1024 for sz in spill_sizes)
        and bool(bash_calls)
        and (any("SPILL_TAIL_MARKER" in c["text"] for c in read_calls) if cx.gateway else True)
    )
    cx.checks.add(
        "bash 大输出溢出到工作区 .zhuye/spill/ 并可被 read 读回",
        spill_ok,
        f"spill_files={spill_files}, bash={len(bash_calls)}, read={len(read_calls)}",
    )


TOOLS_BUILTIN_CORE = lib.Scenario(
    "tools_builtin_core",
    "内建核心工具全覆盖 + bash 大输出 .zhuye/spill/ 落盘与 read 读回",
    _run_tools_builtin_core,
    effort="medium",
)


# ── 2) workspace_files_and_media ─────────────────────────────────────────────


def _run_workspace_files_media(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        tool_msgs = [m for m in msgs if m.get("role") == "tool"]
        if len(tool_msgs) == 0:
            extra_target = None
            for line in blob.splitlines():
                pass
            m = re.search(r"EXTRA_PATH=([^\s\\\"]+)", blob)
            extra_target = m.group(1) if m else "extra/secret_ok.txt"
            return [_tool("read", {"path": extra_target})]
        if len(tool_msgs) == 1:
            m2 = re.search(r"PNG_PATH=([^\s\\\";。，]+)", blob)
            png_target = m2.group(1) if m2 else "sample.png"
            return [_tool("image_view", {"path": png_target})]
        return [_text("EXTRA_AND_IMAGE_READ_OK")]

    env = cx.env(router_override=router if cx.gateway else None)
    extra_dir = os.path.join(env.work, "extra_ws")
    os.makedirs(extra_dir, exist_ok=True)
    extra_file = os.path.join(extra_dir, "added_note.txt")
    with open(extra_file, "w", encoding="utf-8") as f:
        f.write("EXTRA_DIR_MARKER_321\n")

    # 注意：必须在 open_session 前配置多目录，以便 thread_factory 将 extra_dir 并入 sandbox_writable！
    app = cx.app(env, open_session=False, set_effort=False)
    app.invoke("zhuye_set_workspace_dirs", {"main": env.ws, "additional": [extra_dir, extra_dir, env.ws]})
    dirs_snap = app.invoke("zhuye_current_workspace_dirs")
    additional = (dirs_snap or {}).get("additional") or []
    cx.checks.add(
        "zhuye_set_workspace_dirs 校验去重且 zhuye_current_workspace_dirs 回读一致",
        additional == [extra_dir],
        f"dirs={dirs_snap}",
    )

    app.open_session(effort=cx.effort())

    # 文件 CRUD + 搜索 + 越界拦截
    target_txt = os.path.join(env.ws, "desk_note.txt")
    app.invoke("zhuye_write_file", {"path": target_txt, "content": "桌面端BM25全文检索探针内容\n"})
    read_res = app.invoke("zhuye_read_file", {"path": target_txt})
    listing = app.invoke("zhuye_list_dir", {"path": env.ws, "maxDepth": 2})
    hits = app.invoke(
        "zhuye_search_files",
        {"query": "BM25全文检索探针", "path": env.ws, "maxResults": 5, "rank": "bm25"},
    )
    escape_err = app.invoke_err("zhuye_read_file", {"path": "../../../etc/passwd"})
    crud_ok = (
        read_res.get("content") == "桌面端BM25全文检索探针内容\n"
        and any(e.get("name") == "desk_note.txt" for e in (listing.get("entries") or []))
        and bool(hits.get("hits"))
        and bool(escape_err)
    )
    cx.checks.add(
        "桌面文件 CRUD / BM25 搜索 / 越界逃逸拦截全通",
        crud_ok,
        f"hits={len(hits.get('hits') or [])}, err={escape_err}",
    )

    # 上传净化落盘 + 真实 PNG/JPEG 媒体处理
    up = app.invoke(
        "zhuye_ingest_upload",
        {"filename": "../报告:final?.txt", "base64": base64.b64encode(b"upload-body").decode()},
    )
    up_path = str(up.get("path") or "")
    uploads_prefix = os.path.join(env.ws, ".zhuye", "uploads")
    with open(up_path, "rb") as f:
        up_bytes = f.read()

    png_path = os.path.join(env.ws, "sample.png")
    jpg_path = os.path.join(env.ws, "sample.jpg")
    with open(png_path, "wb") as f:
        f.write(_make_png_bytes())

    b64_info = app.invoke("zhuye_read_image_base64", {"path": png_path})
    caps = app.invoke("zhuye_media_capabilities")
    app.invoke(
        "zhuye_image_process",
        {"spec": {"inputPath": png_path, "outputPath": jpg_path, "format": "jpeg"}},
    )
    media_list = app.invoke("zhuye_list_media", {"dir": env.ws})
    media_ok = (
        up_path.startswith(uploads_prefix)
        and ".." not in up_path
        and up_bytes == b"upload-body"
        and b64_info.get("mime_type") == "image/png"
        and isinstance(caps, dict)
        and os.path.isfile(jpg_path)
        and any("sample.jpg" in str(m.get("path") or "") for m in (media_list or []))
    )
    cx.checks.add(
        "上传路径净化落盘 + 图像 base64 读取 + PNG→JPEG 媒体转换与列举通过",
        media_ok,
        f"up_path={up_path}, media_count={len(media_list or [])}",
    )

    # 附加目录读取 + 内联图片 UserInputItem + image_view 工具
    t_img = app.turn(
        items=[
            {
                "type": "text",
                "text": f"请读取附加目录文件 EXTRA_PATH={extra_file} 并查看图片 PNG_PATH=sample.png。",
            },
            {
                "type": "image",
                "data": b64_info["base64"],
                "mime_type": "image/png",
            },
        ],
        timeout=cx.timeout(),
    )
    read_calls = lib.tool_calls_by_name(t_img, "read")
    img_calls = lib.tool_calls_by_name(t_img, "image_view")
    if cx.gateway:
        extra_ok = any("EXTRA_DIR_MARKER_321" in c["text"] for c in read_calls)
        view_ok = bool(img_calls) and not img_calls[0]["is_error"]
    else:
        extra_ok = t_img.completed
        view_ok = t_img.completed
    cx.checks.add(
        "附加工作区目录进入沙箱可读 + 内联 image 与 image_view 工具正常",
        t_img.completed and extra_ok and view_ok,
        f"read={len(read_calls)}, image_view={len(img_calls)}, status={t_img.status}",
    )


WORKSPACE_FILES_MEDIA = lib.Scenario(
    "workspace_files_and_media",
    "多目录工作区 + 文件 CRUD/搜索/越界拒 + 上传净化 + 真实 PNG/JPEG 处理与内联图像",
    _run_workspace_files_media,
    effort="low",
)


# ── 3) git_worktree_and_shell ────────────────────────────────────────────────


def _init_git_repo(ws: str) -> None:
    def git(*args: str) -> None:
        subprocess.run(["git", *args], cwd=ws, check=True, capture_output=True)

    git("init", "-q", "-b", "main")
    git("config", "user.email", "desktop-e2e@example.invalid")
    git("config", "user.name", "Desktop E2E")
    with open(os.path.join(ws, "README.md"), "w", encoding="utf-8") as f:
        f.write("baseline\n")
    git("add", "README.md")
    git("commit", "-qm", "chore: baseline")


def _run_git_worktree_shell(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if '"name": "ExitWorktree"' in blob:
            return [_text("WORKTREE_TOOL_DONE")]
        if '"name": "EnterWorktree"' in blob:
            return [_tool("ExitWorktree", {"action": "keep"})]
        return [_tool("EnterWorktree", {"name": "agent-wt"})]

    env = cx.env(setup=_init_git_repo, router_override=router if cx.gateway else None)
    app = cx.session(env)

    # 1) 桌面 Git 全套 IPC
    with open(os.path.join(env.ws, "README.md"), "w", encoding="utf-8") as f:
        f.write("baseline\nmodified-line\n")

    st0 = app.invoke("zhuye_git_status")
    app.invoke("zhuye_git_stage", {"paths": ["README.md"]})
    diff_staged = str(app.invoke("zhuye_git_diff", {"staged": True}))
    app.invoke("zhuye_git_unstage", {"paths": ["README.md"]})
    diff_unstaged = str(app.invoke("zhuye_git_diff", {"staged": False}))
    app.invoke("zhuye_git_stage", {"paths": ["README.md"]})
    app.invoke("zhuye_git_commit", {"message": "feat: desktop git probe"})
    logs = app.invoke("zhuye_git_log", {"limit": 5})

    subprocess.run(["git", "branch", "side-branch"], cwd=env.ws, check=True, capture_output=True)
    branches = app.invoke("zhuye_git_branches")
    app.invoke("zhuye_git_checkout", {"branch": "side-branch"})
    app.invoke("zhuye_git_checkout", {"branch": "main"})

    git_ok = (
        bool(st0.get("is_repo"))
        and "+modified-line" in diff_staged
        and "+modified-line" in diff_unstaged
        and any("feat: desktop git probe" in str(e.get("subject") or "") for e in (logs or []))
        and bool(branches)
    )
    cx.checks.add(
        "zhuye_git_* 全流程（status/stage/diff/unstage/commit/log/branches/checkout）通过",
        git_ok,
        f"logs={len(logs or [])}",
    )

    # 2) Worktree 创建/列表/脏树拒绝/强删/清理
    wt = app.invoke("zhuye_create_worktree", {"name": "wt-desktop", "branch": None, "path": None})
    wt_path = str(wt.get("path") or "")
    wt_list = app.invoke("zhuye_list_worktrees")
    listed_ok = any(w.get("path") == wt_path and w.get("isolated") is True for w in (wt_list or []))

    with open(os.path.join(wt_path, "dirty.txt"), "w", encoding="utf-8") as f:
        f.write("dirty\n")
    dirty_err = app.invoke_err("zhuye_remove_worktree", {"path": wt_path, "force": False})
    app.invoke("zhuye_remove_worktree", {"path": wt_path, "force": True})
    app.invoke("zhuye_prune_worktrees")

    cx.checks.add(
        "zhuye_*_worktree（新建隔离树/列表/脏树禁删/force 删除/prune）通过",
        bool(wt_path) and listed_ok and bool(dirty_err) and not os.path.exists(wt_path),
        f"wt_path={wt_path}, listed_ok={listed_ok}",
    )

    # 3) 桌面 shell 会话注册与幂等 kill
    sh = app.invoke("zhuye_run_shell", {"cmd": "echo desktop-shell-ok"})
    sh_id = str(sh.get("id") or "")
    sh_list = app.invoke("zhuye_list_shell_sessions")
    app.invoke("zhuye_kill_shell", {"sessionId": sh_id})
    app.invoke("zhuye_kill_shell", {"sessionId": sh_id})  # 幂等再杀
    cx.checks.add(
        "zhuye_run_shell / list_shell_sessions / 幂等 kill_shell 通过",
        bool(sh_id) and sh_id in (sh_list or []),
        f"sh_id={sh_id}, list={sh_list}",
    )

    # 4) 模型侧 EnterWorktree / ExitWorktree 回合（Gateway 轨确定演练）
    if cx.gateway:
        t_wt = app.turn("请使用 EnterWorktree 创建临时工作树，再 ExitWorktree 退出。", timeout=cx.timeout())
        cx.checks.add(
            "模型 EnterWorktree / ExitWorktree 工具闭环通过",
            t_wt.completed and "EnterWorktree" in t_wt.tool_names,
            f"tools={t_wt.tool_names}",
        )


GIT_WORKTREE_SHELL = lib.Scenario(
    "git_worktree_and_shell",
    "Git 全流程 + Worktree 创建/脏删拦截/清理 + 桌面 Shell 会话管理",
    _run_git_worktree_shell,
    effort="low",
)


SCENARIOS = [
    TOOLS_BUILTIN_CORE,
    WORKSPACE_FILES_MEDIA,
    GIT_WORKTREE_SHELL,
]
