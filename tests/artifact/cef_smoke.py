#!/usr/bin/env python3
"""验证发布包内置 CEF 的离线页面、渲染帧和 CDP 通道。"""
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time


def run(sidecar, cef_dir):
    sidecar = Path(sidecar).resolve()
    cef_dir = Path(cef_dir).resolve()
    with tempfile.TemporaryDirectory(prefix="zhuye-cef-smoke-") as root:
        root = Path(root)
        page = root / "index.html"
        page.write_text("<title>离线验证</title><h1>zhuye-offline-ok</h1>", encoding="utf-8")
        env = os.environ.copy()
        for key in ("ZHUYE_CEF_DIR", "ZHUYE_BROWSER_HOST", "ZHUYE_SIDECAR_TEST_PATTERN",
                    "ZHUYE_SURF_SERVICE", "ZHUYE_SURF_COOKIE"):
            env.pop(key, None)
        env.update(HOME=str(root), USERPROFILE=str(root), ZHUYE_HOME=str(root / "zhuye"))
        if sys.platform.startswith("linux"):
            env["LD_LIBRARY_PATH"] = str(cef_dir) + os.pathsep + env.get("LD_LIBRARY_PATH", "")
        if sys.platform == "win32":
            env["PATH"] = str(cef_dir) + os.pathsep + env.get("PATH", "")
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
            listener.settimeout(1)
            command = [str(sidecar), "--connect", "127.0.0.1:%d" % listener.getsockname()[1],
                       "--cef-dir", str(cef_dir), "--profile-dir", str(root / "profile")]
            with (root / "sidecar.log").open("w+") as log:
                start = time.monotonic()
                proc = subprocess.Popen(command, env=env, stdout=log, stderr=log)
                try:
                    deadline = time.monotonic() + 300
                    while True:
                        try:
                            conn, _ = listener.accept()
                            break
                        except socket.timeout:
                            if proc.poll() is not None:
                                raise RuntimeError("Sidecar 启动失败，退出码 %s" % proc.returncode)
                            if time.monotonic() >= deadline:
                                raise RuntimeError("Sidecar 连接超时")
                    with conn:
                        conn.settimeout(180)

                        def read_exact(n):
                            data = b""
                            while len(data) < n:
                                chunk = conn.recv(n - len(data))
                                if not chunk:
                                    raise RuntimeError("Sidecar 提前关闭连接")
                                data += chunk
                            return data

                        def receive():
                            length = struct.unpack("<I", read_exact(4))[0]
                            if not 0 < length <= 32 * 1024 * 1024:
                                raise RuntimeError("无效 IPC 长度")
                            return json.loads(read_exact(length))

                        def send(obj):
                            payload = json.dumps(obj, ensure_ascii=False).encode()
                            conn.sendall(struct.pack("<I", len(payload)) + payload)

                        ready = receive()
                        if ready.get("event") != "ready" or not ready.get("cef_active"):
                            raise RuntimeError("CEF 未就绪: " + repr(ready))
                        send({"op": "create_tab", "tab_id": "smoke", "initial_url": page.as_uri(),
                              "width": 160, "height": 90, "scale_factor": 1.0,
                              "shm_path": str(root / "frame.shm"), "tab_slot": None})
                        frame = False
                        cdp = False
                        request_id = 1
                        deadline = time.monotonic() + 180
                        while time.monotonic() < deadline and not (frame and cdp):
                            msg = receive()
                            event = msg.get("event")
                            if event == "error":
                                raise RuntimeError(str(msg))
                            if event == "frame_ready":
                                transport = msg.get("transport", {})
                                shm = Path(transport.get("shm_path", ""))
                                frame = (msg.get("width", 0) > 0 and msg.get("height", 0) > 0
                                         and transport.get("kind") == "shm_triple_buffer"
                                         and transport.get("seq", 0) > 0
                                         and shm.is_file() and shm.stat().st_size > 128)
                            if event == "tab_state_changed" and not msg.get("loading"):
                                send({"op": "cdp_request", "tab_id": "smoke", "request_id": request_id,
                                      "method": "Runtime.evaluate",
                                      "params": {"expression": "document.body.innerText"}})
                                request_id += 1
                            if event == "cdp_response" and msg.get("error") is None:
                                cdp = "zhuye-offline-ok" in json.dumps(msg.get("result"))
                        if not (frame and cdp):
                            raise RuntimeError("未收到页面帧和 CDP 响应")
                        result = "CEF %s 本地页面首帧与 CDP 验证通过，耗时 %.2f 秒，Sidecar %s" % (os.environ.get("CEF_SMOKE_LABEL", "optimized"), time.monotonic() - start, sidecar)
                        print(result)
                        report = os.environ.get("CEF_SMOKE_REPORT")
                        if report:
                            with open(report, "a", encoding="utf-8") as out:
                                out.write(result + "\n")
                        send({"op": "shutdown"})
                        proc.wait(timeout=60)
                except Exception:
                    log.flush()
                    log.seek(0)
                    print(log.read()[-6000:], file=sys.stderr)
                    raise
                finally:
                    if proc.poll() is None:
                        proc.kill()
                        proc.wait()


if __name__ == "__main__":
    run(sys.argv[1], sys.argv[2])
