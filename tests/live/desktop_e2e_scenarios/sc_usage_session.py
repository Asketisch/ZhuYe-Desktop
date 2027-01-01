"""usage 组：会话分叉/导入/无归属，以及图片、文件、技能输入载荷。"""

from __future__ import annotations

import json
import os
import shutil
import struct
import zlib

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _echo() -> dict:
    return {"type": "request_echo"}


def _png_bytes() -> bytes:
    """生成 2x2 PNG，供本地图片载荷使用。"""

    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = b"\x00" + bytes((20, 80, 160, 255)) * 2
    ihdr = struct.pack(">IIBBBBB", 2, 2, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw * 2)) + chunk(b"IEND", b"")


def _req_blob(env: lib.DesktopEnv, idx: int = -1) -> str:
    reqs = list(getattr(env.gateway, "requests", []) or [])
    if not reqs:
        return ""
    return json.dumps(reqs[idx], ensure_ascii=False)


def _run_session_gaps(cx: lib.DesktopCtx) -> None:
    env = cx.env(script_override=[_text("FORK_T1_OK"), _text("FORK_T2_OK"), _echo(), _echo(), _text("UNASSIGNED_OK")] if cx.gateway else None)
    app = cx.session(env)
    sid = app.session_id
    assert sid is not None

    t1 = app.turn("FORK_MARK_ONE: 第一回合。", timeout=cx.timeout())
    turn1 = lib._msg(t1.terminal).get("turn_id") if t1.terminal else None
    t2 = app.turn("FORK_MARK_TWO: 第二回合。", timeout=cx.timeout())
    forked = app.invoke("zhuye_fork_session", {"id": sid, "upToTurnId": turn1})
    if isinstance(forked, dict):
        fork_sid = str(forked.get("session_id") or forked.get("id") or "")
    else:
        fork_sid = str(forked or "")
    try:
        app.wait(lambda e: lib.etype(e) == "session_forked", timeout=8.0, what="session_forked")
        fork_seen = True
    except lib.WaitTimeout:
        fork_seen = any(lib.etype(e) == "session_forked" for e in app.events)
    fork_blob = "".join(
        open(path, encoding="utf-8").read() for path in env.rollout_files(fork_sid)
    ) if fork_sid else ""
    app.invoke("zhuye_bind_session", {"id": fork_sid})
    replay = json.dumps(app.invoke("zhuye_replay_session", {"id": fork_sid}) or [], ensure_ascii=False)
    history = fork_blob + replay
    t_fork = app.turn("FORK_AFTER: 分叉后续聊。", timeout=cx.timeout())
    cx.checks.add(
        "按回合分叉后新会话只保留目标回合及之前历史",
        t1.completed
        and t2.completed
        and bool(fork_sid)
        and fork_sid != sid
        and "FORK_MARK_ONE" in history
        and "FORK_MARK_TWO" not in history
        and t_fork.completed
        and fork_seen,
        f"fork_sid={fork_sid}, replay_has_t1={'FORK_MARK_ONE' in history}, replay_has_t2={'FORK_MARK_TWO' in history}, fork_seen={fork_seen}, status={t_fork.status}",
    )

    # 导出原生 rollout 后再导入。同 ID 已存在会被跳过，因此先删原会话再导入。
    src_files = env.rollout_files(sid)
    import_dir = os.path.join(env.work, "import-src")
    os.makedirs(import_dir, exist_ok=True)
    copied = []
    for path in src_files:
        dst = os.path.join(import_dir, os.path.basename(path))
        shutil.copy2(path, dst)
        copied.append(dst)
    app.invoke("zhuye_delete_session", {"id": sid})
    report = app.invoke("zhuye_import_sessions", {"paths": copied, "kind": "zhuye_jsonl"}) or {}
    imported = report.get("imported") or []
    imported_id = str((imported[0] or {}).get("thread_id") or (imported[0] or {}).get("session_id") or "") if imported else ""
    listed = app.invoke("zhuye_list_sessions") or []
    listed_ids = {str(item.get("session_id") or item.get("id") or "") for item in listed if isinstance(item, dict)}
    if imported_id:
        app.invoke("zhuye_bind_session", {"id": imported_id})
        t_imp = app.turn("IMPORT_CONTINUE: 导入后继续。", timeout=cx.timeout())
        import_ok = t_imp.completed and imported_id in listed_ids
        import_status = t_imp.status
    else:
        import_ok = False
        import_status = "missing"
    cx.checks.add(
        "外部会话导入后可恢复并继续对话",
        bool(copied) and bool(imported) and import_ok,
        f"imported={imported_id}, listed={imported_id in listed_ids}, status={import_status}, report_keys={list(report)[:8]}",
    )
    app.close()

    env_u = cx.env(script_override=[_text("UNASSIGNED_OK")] if cx.gateway else None)
    app_u = cx.app(env_u, label="unassigned", open_session=False)
    app_u.invoke("zhuye_clear_workspace")
    current = str(app_u.invoke("zhuye_current_workspace") or "")
    sid_u = str(app_u.invoke("zhuye_create_session"))
    app_u.invoke("zhuye_bind_session", {"id": sid_u})
    t_u = app_u.turn("UNASSIGNED_MARK: 无归属会话首轮。", timeout=cx.timeout())
    listed_u = app_u.invoke("zhuye_list_sessions") or []
    hit = next((item for item in listed_u if str(item.get("session_id") or item.get("id") or "") == sid_u), {})
    ws_u = str((hit or {}).get("workspace") or current)
    isolated = ".zhuye/scratch" in current and ".zhuye/scratch" in ws_u
    cx.checks.add(
        "未绑定工作区时开会话进入隔离目录且首轮完成",
        t_u.completed and isolated and bool(sid_u),
        f"current={current!r}, ws={ws_u!r}, status={t_u.status}",
    )


USAGE_SESSION_GAPS = lib.Scenario(
    "usage_session_fork_import",
    "按回合分叉、外部会话导入与无归属会话首轮",
    _run_session_gaps,
    effort="low",
    gateway_only=True,
)


def _run_input_payloads(cx: lib.DesktopCtx) -> None:
    env = cx.env(script_override=[_echo(), _echo(), _echo()] if cx.gateway else None)
    app = cx.session(env)
    png_path = os.path.join(env.ws, "local-shot.png")
    with open(png_path, "wb") as f:
        f.write(_png_bytes())
    note_path = os.path.join(env.ws, "payload-note.txt")
    with open(note_path, "w", encoding="utf-8") as f:
        f.write("FILE_REF_MARK_42\n")
    skill_dir = os.path.join(env.ws, ".zhuye", "skills", "usage-skill")
    os.makedirs(skill_dir, exist_ok=True)
    with open(os.path.join(skill_dir, "SKILL.md"), "w", encoding="utf-8") as f:
        f.write("---\nname: usage-skill\ndescription: 使用清单技能\n---\nSKILL_REF_BODY_88\n")
    app.invoke("zhuye_rescan_extensions", {"skills": True, "commands": True})

    t_img = app.turn(
        items=[
            {"type": "text", "text": "LOCAL_IMAGE_MARK: 查看这张本地图片。"},
            {"type": "local_image", "path": png_path},
        ],
        timeout=cx.timeout(),
    )
    img_reqs = list(getattr(env.gateway, "requests", []) or [])
    img_blob = json.dumps(img_reqs[0], ensure_ascii=False) if img_reqs else ""
    cx.checks.add(
        "提交 LocalImage 路径后请求带上该图片且回合完成",
        t_img.completed and ("image/png" in img_blob or "137, 80, 78, 71" in img_blob or "image_url" in img_blob),
        f"status={t_img.status}, blob_has_png={'image/png' in img_blob}",
    )

    t_file = app.turn(
        items=[
            {"type": "text", "text": "FILE_REF_TURN: 读取引用文件。"},
            {"type": "file", "path": "payload-note.txt"},
        ],
        timeout=cx.timeout(),
    )
    file_blob = _req_blob(env)
    cx.checks.add(
        "提交 File 载荷后后续请求包含该文件路径或正文",
        t_file.completed and "@payload-note.txt" in file_blob,
        f"status={t_file.status}, has_file={'payload-note.txt' in file_blob}",
    )

    t_skill = app.turn(
        items=[
            {"type": "text", "text": "SKILL_REF_TURN: 按技能继续。"},
            {"type": "skill", "name": "usage-skill"},
        ],
        timeout=cx.timeout(),
    )
    skill_blob = _req_blob(env)
    cx.checks.add(
        "提交 Skill 载荷后技能正文进入本轮上下文",
        t_skill.completed and "SKILL_REF_BODY_88" in skill_blob,
        f"status={t_skill.status}, has_skill={'usage-skill' in skill_blob}",
    )


USAGE_INPUT_PAYLOADS = lib.Scenario(
    "usage_input_payloads",
    "本地图片、文件引用与技能引用进入真实回合",
    _run_input_payloads,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_SESSION_GAPS, USAGE_INPUT_PAYLOADS]
