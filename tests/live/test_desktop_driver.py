"""桌面驱动的永久反例：用纯内存作用域事件流证伪旧误判路径，不启动桥。

每个用例对应一个曾真实复现的误判（错轮终态、他轮终态、跳过被算成功、待续作首轮被判成功等），
在当前驱动上必须通过；旧判定语义副本上应失败（见 test_反向验证_旧语义被探针识别）。
"""
from __future__ import annotations

import io
import queue
import sys
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import desktop_e2e_lib as lib  # noqa: E402


def fake_app(events, sid='S1', scoped=None):
    app = lib.DesktopApp.__new__(lib.DesktopApp)
    app.scoped, app._faults, app._submissions = [], [], {}
    app._changed = threading.Condition()
    app._ended, app._answers, app._claimed_interactions = set(), set(), set()
    app.gateway_mode, app.proc, app._seq, app._wait_pos = True, None, 0, 0
    app._resp_lock, app._pending_resp, app._q, app._bg_q = threading.Lock(), {}, queue.Queue(), queue.Queue()
    app._submissions['sub1'] = (sid, 0)
    # ready 帧自报作用域能力；默认不置位，桥未启用作用域时不得调用排空屏障。
    app.ready_info = {'ready': True} if scoped is None else {'ready': True, 'scoped': scoped}
    app.calls = []

    def invoke(cmd, args=None, timeout=60):
        app.calls.append(cmd)

    app.invoke = invoke
    for s, e in events:
        app._observe({'session_id': s, 'event': e})
    return app


def ev(t, sid='S1', ident='sub1', **m):
    return (sid, {'type': t, 'id': ident, 'msg': {'type': t, **m}})


def started(turn='T1', sid='S1', ident='sub1'):
    return ev('turn_started', sid, ident, turn_id=turn)


def complete(turn='T1', status='success', sid='S1', ident='sub1', **m):
    return ev('turn_complete', sid, ident, turn_id=turn, status=status, **m)


CASES: dict[str, callable] = {}


def case(name):
    def deco(fn):
        CASES[name] = fn
        return fn
    return deco


@case('正常对照：匹配启动/终态 → 成功')
def _():
    app = fake_app([started(), complete()])
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded and t.turn_id == 'T1' and t.continuation_ids == [] and not app._faults


@case('错轮终态不得当作本提交终态')
def _():
    app = fake_app([started(), complete(turn='OTHER')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '轮次错配' in str(e), e


@case('无启动的终态被拒绝')
def _():
    app = fake_app([complete()])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '缺少对应启动' in str(e), e


@case('他会话终态不得被当作本会话终态')
def _():
    app = fake_app([started(), complete(sid='OTHER'), complete(turn='T2')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '轮次错配' in str(e), e


@case('max_iterations 不得判为成功')
def _():
    app = fake_app([started(), complete(status='max_iterations')])
    t = app.wait_turn_end('sub1', timeout=1, expected='any')
    assert not t.succeeded and t.status == 'max_iterations'
    app = fake_app([started(), complete(status='max_iterations')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '终态应为 success' in str(e), e


@case('turn_aborted 不得判为成功')
def _():
    app = fake_app([started(), ev('turn_aborted', turn_id='T1', reason={'type': 'user_interrupt'})])
    t = app.wait_turn_end('sub1', timeout=1, expected='any')
    assert not t.succeeded and not t.completed and t.aborted_reason == {'type': 'user_interrupt'}
    app = fake_app([started(), ev('turn_aborted', turn_id='T1', reason={'type': 'user_interrupt'})])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断：中止被判成功')
    except AssertionError as e:
        assert '终态应为 success' in str(e), e


@case('pending_continuation 未收敛不得判成功')
def _():
    app = fake_app([started(), complete(has_pending_continuation=True)])
    try:
        app.wait_turn_end('sub1', timeout=0.5)
        raise SystemExit('未阻断')
    except lib.WaitTimeout as e:
        assert '后续续作' in str(e), e


@case('续作链真实收敛后成功并记录 continuation_ids')
def _():
    app = fake_app([started(), complete(has_pending_continuation=True),
                    started(turn='T2', ident='goal-cont-1'), complete(turn='T2', ident='goal-cont-1')])
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded and t.continuation_ids == ['goal-cont-1'] and t.turn_id == 'T2'


@case('续作期间出现客户端提交 ID 被拒绝')
def _():
    app = fake_app([started(), complete(has_pending_continuation=True), started(turn='T2', ident='sub2')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '非内部轮次' in str(e), e


@case('空提交 ID 的远程断线错误不归因给已完成提交')
def _():
    app = fake_app([started(), complete(),
                    ev('turn_aborted', ident='', turn_id='RT1', reason={'type': 'error', 'code': 'remote_disconnected'}),
                    ev('error', ident='', code='remote_ssh_disconnected')])
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded and not app._faults, app._faults
    # 对照：终态既无提交 ID 也无轮次 ID，属于无法归属的故障，必须记录并阻断后续等待。
    app = fake_app([started(), complete(), ev('turn_aborted', ident='', turn_id='')])
    assert any('缺少轮次 ID' in f for f in app._faults), app._faults
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断：无法归属的终态未阻断等待')
    except AssertionError as e:
        assert '缺少轮次 ID' in str(e), e


@case('收尾后同一提交的错误记为故障')
def _():
    app = fake_app([started(), complete(), ev('error', code='late_error')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断：收尾后错误未被发现')
    except AssertionError as e:
        assert '收尾后' in str(e), e
    assert any('收尾后' in f for f in app._faults), app._faults


@case('重复终态记为故障')
def _():
    app = fake_app([started(), complete(), complete()])
    try:
        app.wait_turn_end('sub1', timeout=1)
    except AssertionError as e:
        assert '重复终态' in str(e), e


@case('终态缺少 turn_id 被拒绝')
def _():
    app = fake_app([started(), ev('turn_complete', status='success')])
    try:
        app.wait_turn_end('sub1', timeout=1)
        raise SystemExit('未阻断')
    except AssertionError as e:
        assert '轮次错配' in str(e) or 'turn_id' in str(e), e


@case('作用域 wait 不读取兼容队列')
def _():
    app = fake_app([started()])
    app._q.put({'type': 'turn_started', 'id': 'compat', 'msg': {'type': 'turn_started', 'turn_id': 'X'}})
    e = app.wait(lambda e: True, timeout=1)
    assert e['id'] == 'sub1', e


@case('等待一个会话不得吃掉另一会话的事件')
def _():
    app = fake_app([started(), started(turn='TX', sid='S2', ident='subX'), complete()])
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded
    assert len(app.scoped_events('S2')) == 1


@case('桥未启用作用域事件时终态不得调用排空屏障')
def _():
    app = fake_app([started(), complete()], scoped=False)
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded
    assert '__flush_scoped' not in app.calls


@case('桥启用作用域事件时终态必须调用排空屏障')
def _():
    app = fake_app([started(), complete()], scoped=True)
    t = app.wait_turn_end('sub1', timeout=1)
    assert t.succeeded
    assert '__flush_scoped' in app.calls


class ScopedFlushCapabilityTest(unittest.TestCase):
    """桥未启用作用域事件时不得调用 __flush_scoped。

    Windows SSH 验收用未启用作用域的桥启动宿主，驱动若照常排空就会把「能力未开启」
    误报成驱动故障（IpcError: 作用域事件未启用或已断开）。
    """

    class _Proc:
        def __init__(self):
            self.stdin = io.StringIO()
            self.stdout = None

        def poll(self):
            return None

        def wait(self, timeout=None):
            return 0

        def kill(self):
            pass

    def _app(self, scoped):
        app = lib.DesktopApp.__new__(lib.DesktopApp)
        app.ready_info = {'ready': True, 'scoped': scoped}
        app.proc = self._Proc()
        app._closing = False
        app._ready_ok = True
        app._reader = None
        app._events_file = app._bg_events_file = app._stderr_file = None
        app._faults = []
        app.calls = []

        def invoke(cmd, args=None, timeout=60):
            app.calls.append(cmd)
            if cmd == '__flush_scoped':
                raise lib.IpcError(cmd, {'msg': '作用域事件未启用或已断开'})

        def invoke_raw(cmd, args=None, timeout=3.0):
            app.calls.append(cmd)
            return True, None

        app.invoke = invoke
        app.invoke_raw = invoke_raw
        return app

    def test_未启用作用域时关闭不误报排空故障(self):
        app = self._app(False)
        app.close()
        self.assertEqual(app._faults, [])
        self.assertNotIn('__flush_scoped', app.calls)
        self.assertIn('__bridge_exit', app.calls)

    def test_启用作用域时关闭必须排空屏障(self):
        app = self._app(True)
        app.close()
        self.assertIn('__flush_scoped', app.calls)
        self.assertIn('关闭前排空桥失败', app._faults)



class DriverVerdictProbes(unittest.TestCase):
    """每个反例以独立测试方法运行，失败时能定位到具体误判路径。"""

    def _run(self, name):
        # 让反例中的 SystemExit 以测试失败形式暴露。
        import contextlib, io
        with contextlib.redirect_stdout(io.StringIO()):
            CASES[name]()


def _make(name, fn):
    def test(self):
        try:
            fn()
        except SystemExit as exc:
            self.fail(f'{name}: {exc}')
        except AssertionError as exc:
            raise AssertionError(f'{name}: {exc}') from exc
    test.__name__ = 'test_' + name
    return test


for _name, _fn in CASES.items():
    setattr(DriverVerdictProbes, 'test_' + _name, _make(_name, _fn))


class ReceiptGateGapMarkerTest(unittest.TestCase):
    """缺口登记(state/reason/expires)整层替代场景映射，不得被当成必需断言。"""

    def test_gap_layer_is_not_treated_as_scenario(self):
        import json
        import tempfile

        from desktop_results import required_assertions

        def journey(desktop_layer):
            return {"branches": {"b": {"layers": {"desktop": desktop_layer}}}}

        with tempfile.TemporaryDirectory() as tmp:
            manifest = Path(tmp) / "agent_coverage.json"
            payload = {"journeys": {
                "J01": journey({"alpha": ["检查1"]}),
                "J11": journey({"state": "gap", "reason": "缺口", "expires": "2099-01-01"}),
            }}
            manifest.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
            self.assertEqual(required_assertions("alpha", str(manifest)), ["检查1"])
            with self.assertRaises(ValueError):
                required_assertions("state", str(manifest))


if __name__ == '__main__':
    unittest.main()
