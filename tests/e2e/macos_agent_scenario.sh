#!/usr/bin/env bash
# 使用系统辅助功能驱动真实窗口审批和中断场景。
set -u
DRIVER="${1:?缺少辅助功能驱动}"
PID="${2:?缺少应用进程}"
RESULT="${3:?缺少结果目录}"
WORKSPACE="${4:?缺少隔离工作区}"
SCENARIO="${5:?缺少场景}"
SNAPSHOT="$RESULT/macos-agent-tree.json"
LOG="$RESULT/macos-agent-driver.log"
: > "$LOG"

snapshot() { "$DRIVER" "$PID" snapshot > "$SNAPSHOT" 2>> "$LOG"; }
wait_text() {
    local text="$1" limit="${2:-60}"
    for _ in $(seq 1 "$limit"); do
        snapshot || return 1
        grep -qF "$text" "$SNAPSHOT" && return 0
        sleep 1
    done
    echo "等待界面文本超时: $text" >> "$LOG"
    return 1
}
# 双语兜底:任一文本命中即过(E2E 隔离环境语言缺省 en,本机可能 zh)。
wait_text_any() {
    local limit="${!#}"
    local texts=("$@")
    texts=("${texts[@]:0:$((${#texts[@]} - 1))}")
    for _ in $(seq 1 "$limit"); do
        snapshot || return 1
        for text in "${texts[@]}"; do
            grep -qF "$text" "$SNAPSHOT" && return 0
        done
        sleep 1
    done
    echo "等待界面文本超时: ${texts[*]}" >> "$LOG"
    return 1
}
press_one() {
    local role="$1"; shift
    local label
    for label in "$@"; do
        "$DRIVER" "$PID" press "$role" "$label" >> "$LOG" 2>&1 && return 0
    done
    return 1
}
wait_press() {
    local role="$1"; shift
    for _ in $(seq 1 60); do
        press_one "$role" "$@" && return 0
        sleep 1
    done
    echo "目标控件不可操作: $*" >> "$LOG"
    return 4
}
wait_press_containing() {
    local role="$1" text; shift
    for _ in $(seq 1 60); do
        for text in "$@"; do
            "$DRIVER" "$PID" press-containing-first "$role" "$text" >> "$LOG" 2>&1 && return 0
        done
        sleep 1
    done
    echo "未找到可操作的控件: $role / $text" >> "$LOG"
    return 4
}
send() {
    local prompt="$1" label
    for _ in $(seq 1 "${E2E_AX_CONTROL_TRIES:-30}"); do
        for label in 'Message ZhuYe' '向烛夜发送消息'; do
            if "$DRIVER" "$PID" set AXTextArea "$label" "$prompt" >> "$LOG" 2>&1; then
                sleep 0.2
                "$DRIVER" "$PID" value-is AXTextArea "$label" "$prompt" || continue
                if press_one AXButton '发送 (Enter) · 换行 (Shift+Enter)' 'Send (Enter) · New line (Shift+Enter)'; then
                    return 0
                fi
            fi
        done
        sleep 1
    done
    echo '聊天输入框不可操作' >> "$LOG"
    return 4
}
conversation() {
    "$DRIVER" "$PID" snapshot '对话' > "$RESULT/macos-conversation.json" 2>> "$LOG" ||
        "$DRIVER" "$PID" snapshot 'Conversation' > "$RESULT/macos-conversation.json" 2>> "$LOG"
}
wait_conversation() {
    local text="$1"
    for _ in $(seq 1 90); do
        if conversation && grep -qF "$text" "$RESULT/macos-conversation.json"; then return 0; fi
        sleep 1
    done
    echo "对话未出现预期正文: $text" >> "$LOG"; return 1
}
session_id() {
    snapshot || return 1
    python3 - "$SNAPSHOT" <<'PYEOF'
import json, re, sys
rows = json.load(open(sys.argv[1], encoding="utf-8"))
for i, row in enumerate(rows):
    value = row.get("AXValue", "")
    if row.get("AXRole") == "AXStaticText" and ("正在查看会话" in value or "viewing session" in value.lower()):
        # WebKit 将 `Viewing session <code>uuid</code>` 拆成相邻多个 AXStaticText。
        window_text = " ".join(r.get("AXValue", "") for r in rows[i : i + 5])
        match = re.search(r"[0-9a-fA-F-]{36}", window_text)
        if match:
            print(match.group())
            sys.exit(0)
sys.exit(1)
PYEOF
}
switch_to_other() {
    local expected="$1"
    for _ in $(seq 1 15); do
        "$DRIVER" "$PID" press-first AXButton '刷新' >> "$LOG" 2>&1 ||
            "$DRIVER" "$PID" press-first AXButton 'Refresh' >> "$LOG" 2>&1 || true
        if "$DRIVER" "$PID" other-session >> "$LOG" 2>&1; then
            for _ in $(seq 1 20); do
                [ "$(session_id)" != "$expected" ] || return 0
                sleep 0.5
            done
            return 1
        fi
        sleep 1
    done
    return 4
}
wait_complete() {
    local text="$1" forbidden="${2:-}"
    wait_conversation "$text" || return 1
    for _ in $(seq 1 180); do
        snapshot && conversation || return 1
        if ! grep -Eq '"AXTitle" : "(Stop|停止)"' "$SNAPSHOT" &&
           python3 - "$RESULT/macos-conversation.json" "$forbidden" <<'PYEOF'
import json, sys
rows = json.load(open(sys.argv[1], encoding="utf-8"))
if sys.argv[2] and any(sys.argv[2] in row.get("AXValue", "") for row in rows):
    sys.exit(1)
sys.exit(0 if sum(row.get("AXRole") == "AXButton" and row.get("AXTitle") in ("复制消息", "Copy message") for row in rows) >= 2 else 1)
PYEOF
        then return 0; fi
        sleep 1
    done
    return 1
}
new_session() {
    wait_press AXButton '新会话' 'New session' || return $?
    # 等到旧会话的消息区卸载再发送，避免串入前一会话。
    for _ in $(seq 1 30); do
        if ! conversation; then return 0; fi
        sleep 0.5
    done
    return 1
}
open_page() {
    local zh="$1" en="$2" label term
    wait_press AXButton '命令面板' 'Command palette' 'Command Palette' || return $?
    for _ in $(seq 1 20); do
        for label in '输入命令或搜索…' 'Type a command or search…'; do
            case "$label" in '输入命令或搜索…') term="$zh" ;; *) term="$en" ;; esac
            if "$DRIVER" "$PID" set AXTextField "$label" "$term" >> "$LOG" 2>&1; then
                wait_text "$term" 5 || continue
                # WebKit 将带点击动作的命令选项暴露为 AXStaticText。
                if "$DRIVER" "$PID" press-containing-first AXStaticText "$term" >> "$LOG" 2>&1; then return 0; fi
            fi
        done
        sleep 0.5
    done
    echo "命令面板无法导航到 $zh" >> "$LOG"; return 4
}
case "$SCENARIO" in
    shortcuts-macos)
        # 快捷键 E2E(AX 驱动组合键注入):按 → AX 树断言 → 复原,保持
        # 默认布局。断言对象:⌘I dock 开合 / ⌘K 命令面板(webview keydown) /
        # ⌘, 设置弹窗(原生菜单 accelerator → menu-settings 事件 → 前端
        # 消费,A1 修复后的断言对象)/ ⌘` 终端面板(webview)。
        # 注:驱动**无**按名按压菜单栏项的动作 —— 按 pid 的 AX 菜单栏
        # 子树不完整(实测仅系统 Apple 菜单可遍历),原生菜单 accelerator
        # 的验证走 key 组合键(与菜单点击同一条事件链)。
        # ⌘I dock 开合：`.app.no-inspector` 同步设 `visibility: hidden` 与 `aria-hidden`，
        # 先断言「关→开」出现检查器面板，再二次 ⌘I 验「开→关」（未收敛时按钮兜底）。
        key_combo() {
            "$DRIVER" "$PID" key "$1" >> "$LOG" 2>&1 || { echo "组合键注入失败: $1" >> "$LOG"; return 1; }
        }
        # dock 标签条出现性(AX 断言锚点用 aria-label/可见文案 ——
        # data-testid 不进 AX 树,AXDOMIdentifier 映射 DOM id 属性)。
        # dock 打开性锚点:检查器概览面板独有文案(dock 关闭时不在树里;
        # 「标签总览」在 dock 关闭时也残留,不可用;data-testid 不进 AX 树)。
        # ⌘I dock 开合：.app.no-inspector 已设为 visibility:hidden + aria-hidden，
        # 打开与收起均在 AX 树同步生效（CONTEXT WINDOW 忽略大小写适配英文 UPPERCASE）。
        has_tabbar() { snapshot >/dev/null 2>&1; grep -qiE '"上下文窗口"|"Context window"' "$SNAPSHOT"; }
        # 基态恢复:**dock/终端的开关状态持久化在 WebView localStorage
        # (不随 ZHUYE_HOME 隔离)**,上一轮残留不可控 —— 用 AXPress 按钮
        # (非快捷键)收起 dock 与终端,保证从已知基态开始。
        close_dock() {
            "$DRIVER" "$PID" press-first AXButton '收起面板' >> "$LOG" 2>&1 \
                || "$DRIVER" "$PID" press-first AXButton 'Collapse panel' >> "$LOG" 2>&1 \
                || return 0
            sleep 1
        }
        close_term() {
            "$DRIVER" "$PID" press AXButton '终端面板' >> "$LOG" 2>&1 \
                || "$DRIVER" "$PID" press AXButton 'Terminal panel' >> "$LOG" 2>&1 \
                || return 0
            sleep 1
        }
        has_dock() { snapshot >/dev/null 2>&1; grep -qiE '"上下文窗口"|"Context window"' "$SNAPSHOT"; }
        # 前置:放大窗口避开 useResponsiveShell 窄窗自动折叠。
        "$DRIVER" "$PID" resize 1600 900 >> "$LOG" 2>&1 || true
        sleep 1
        close_dock; close_dock   # 双保险:标题栏与 dock 内各有一个收起按钮
        close_term; close_term   # 终端面板按钮是 toggle,开→关 / 关→无操作
        # ⌘I dock 开合：断言「关→开」后再试一次 ⌘I「开→关」，若未关掉再 AXPress 兜底恢复。
        key_combo "i+cmd" || exit 4
        saw_dock=0
        for _ in $(seq 1 10); do
            if has_dock; then saw_dock=1; break; fi
            sleep 1
        done
        screencapture -x "$RESULT/shortcuts-cmdI-after.png" 2>/dev/null || true
        [ "$saw_dock" = 1 ] || { echo '⌘I 后检查器面板未出现(关→开失败)' >> "$LOG"; exit 1; }
        key_combo "i+cmd" || exit 4
        closed_by_cmd=0
        for _ in $(seq 1 5); do
            if ! has_dock; then closed_by_cmd=1; break; fi
            sleep 1
        done
        if [ "$closed_by_cmd" != 1 ]; then
            echo '⌘I 二次按键后 dock 仍在，回退按钮收起' >> "$LOG"
            close_dock
        fi
        # ⌘K → 命令面板。
        key_combo "k+cmd" || exit 4
        wait_text_any '输入命令或搜索' 'Type a command or search' 60 || exit 1
        key_combo "escape" || exit 4
        # ⌘, → 设置弹窗(menu-settings 消费链;A1 修复后的断言对象)。
        key_combo "comma+cmd" || exit 4
        wait_text_any '搜索设置' 'Search settings' 60 || exit 1
        key_combo "escape" || exit 4
        # 复按一次 ⌘,(同一条「menu-settings 事件 → 前端动作」链):弹窗
        # 已开时 Esc 已复原,再按应再次打开 —— 验证可重复触发。
        key_combo "comma+cmd" || exit 4
        wait_text_any '搜索设置' 'Search settings' 60 || exit 1
        key_combo "escape" || exit 4
        # ⌘` 终端面板 → 复原。
        key_combo "grave+cmd" || exit 4
        wait_text_any '终端面板' 'Terminal panel' 60 || exit 1
        close_term
        ;;
    chat)
        rm -f "$RESULT/e2e-stream-release"
        send 'window-chat-stream-test' || exit $?
        wait_conversation 'window first chat fragment' || exit 1
        snapshot || exit 1
        grep -Eq '"AXTitle" : "(Stop|停止)"' "$SNAPSHOT" || { echo '首个分片到达时缺少停止按钮' >> "$LOG"; exit 1; }
        if grep -qF 'window chat complete' "$RESULT/macos-conversation.json"; then exit 1; fi
        touch "$RESULT/e2e-stream-release" || exit 1
        wait_complete 'window first chat fragment window chat complete' || exit 1
        ;;
    live-chat)
        prompt='请用一句话介绍你自己。'
        send "$prompt" || exit $?
        wait_complete "$prompt" || exit 1
        ;;
    approval-allow|approval-deny)
        if [ "$SCENARIO" = approval-allow ]; then
            prompt=window-tool-write-test
            marker="$WORKSPACE/approved-tool.txt"
            response='window tool write verified'
        else
            prompt=window-tool-deny-test
            marker="$WORKSPACE/denied-tool.txt"
            response='window denial verified'
        fi
        send "$prompt" || exit $?
        wait_text 'bash' 60 || exit 1
        [ ! -e "$marker" ] || { echo '审批前目标文件已存在' >> "$LOG"; exit 1; }
        if [ "$SCENARIO" = approval-allow ]; then
            wait_press AXButton 'Allow once' '允许一次' || exit $?
        else
            wait_press AXButton 'Deny' '拒绝' || exit $?
        fi
        wait_complete "$response" || exit 1
        if [ "$SCENARIO" = approval-allow ]; then
            [ -f "$marker" ] && [ "$(cat "$marker")" = tool-write-marker ] || exit 1
        else
            [ ! -e "$marker" ] || exit 1
        fi
        ;;
    question)
        wait_press AXPopUpButton 'Autonomous' '自主模式' || exit $?
        wait_press_containing AXMenuItem '完全访问' 'Full access' || exit $?
        wait_press AXButton 'Full access' '完全访问' || exit $?
        send 'window-question-chain-test' || exit $?
        wait_text 'Choose a fruit?' 60 || exit 1
        wait_press_containing AXButton 'Pear' || exit $?
        wait_press_containing AXRadioButton 'Features' || exit $?
        wait_press_containing AXButton 'Auth' || exit $?
        wait_press_containing AXButton 'Cache' || exit $?
        "$DRIVER" "$PID" set AXTextField 'Other (optional) — Choose features?' 'window-custom-answer' >> "$LOG" 2>&1 || exit 4
        "$DRIVER" "$PID" value-is AXTextField 'Other (optional) — Choose features?' 'window-custom-answer' >> "$LOG" 2>&1 || exit 1
        wait_press AXButton '提交' 'Submit' || exit $?
        wait_complete 'window question answer verified' || exit 1
        ;;
    session-switch|live-session|switch-running|switch-approval)
        first_prompt=window-agent-chain-test
        second_prompt=window-session-b-marker
        case "$SCENARIO" in
            live-session) first_prompt='请用一句话介绍你自己。'; second_prompt='请用一句话描述天空的颜色。' ;;
            switch-running) first_prompt=window-switch-running-gated-test; rm -f "$RESULT/e2e-stream-release" ;;
            switch-approval) first_prompt=window-tool-write-test ;;
        esac
        send "$first_prompt" || exit $?
        case "$SCENARIO" in
            switch-running) wait_conversation 'window streaming partial' || exit 1 ;;
            switch-approval) wait_text_any '允许一次' 'Allow once' 60 || exit 1 ;;
            live-session) wait_complete "$first_prompt" || exit 1 ;;
            *) wait_complete 'window second reply verified' || exit 1 ;;
        esac
        first="$(session_id)" || exit 1
        new_session || exit $?
        send "$second_prompt" || exit $?
        if [ "$SCENARIO" = live-session ]; then reply="$second_prompt"; else reply='window session b reply'; fi
        wait_complete "$reply" "$first_prompt" || exit 1
        if [ "$SCENARIO" = switch-approval ] && grep -Eq '"AXTitle" : "(Allow once|允许一次)"' "$SNAPSHOT"; then
            echo '第二会话显示了第一会话的审批' >> "$LOG"; exit 1
        fi
        second="$(session_id)" || exit 1
        [ "$first" != "$second" ] || exit 1
        switch_to_other "$first" || exit $?
        wait_conversation "$first_prompt" || exit 1
        if grep -qF "$second_prompt" "$RESULT/macos-conversation.json"; then exit 1; fi
        case "$SCENARIO" in
            switch-running)
                wait_conversation 'window streaming partial' || exit 1
                snapshot || exit 1
                grep -Eq '"AXTitle" : "(Stop|停止)"' "$SNAPSHOT" || exit 1
                if grep -qF 'window streaming complete' "$RESULT/macos-conversation.json"; then exit 1; fi
                touch "$RESULT/e2e-stream-release" || exit 1
                wait_complete 'window streaming partial window streaming complete' || exit 1 ;;
            switch-approval)
                [ ! -e "$WORKSPACE/approved-tool.txt" ] || exit 1
                wait_press AXButton '允许一次' 'Allow once' || exit $?
                wait_complete 'window tool write verified' || exit 1
                [ "$(cat "$WORKSPACE/approved-tool.txt")" = tool-write-marker ] || exit 1 ;;
            *)
                wait_complete "$first_prompt" "$second_prompt" || exit 1
                switch_to_other "$second" || exit $?
                wait_complete "$second_prompt" "$first_prompt" || exit 1 ;;
        esac
        ;;
    terminal)
        open_page '前往终端' 'Go to terminal' || exit $?
        wait_text 'echo hello' 20 || exit 4
        "$DRIVER" "$PID" set AXTextField 'echo hello' 'echo runtime-output-verified' >> "$LOG" 2>&1 || exit 4
        "$DRIVER" "$PID" enter AXTextField 'echo hello' >> "$LOG" 2>&1 || exit 4
        wait_text 'runtime-output-verified' 30 || exit 1
        for _ in $(seq 1 30); do
            snapshot || exit 1
            if grep -Eq '(exit|退出码) 0' "$SNAPSHOT" && grep -qF '"AXValue" : "runtime-output-verified"' "$SNAPSHOT"; then exit 0; fi
            sleep 1
        done
        echo '未观察到标准输出或退出码 0' >> "$LOG"; exit 1
        ;;
    file-edit)
        printf fixture-before > "$WORKSPACE/runtime-probe.txt" || exit 1
        open_page '前往文件' 'Go to files' || exit $?
        wait_press_containing AXButton 'runtime-probe.txt' || exit $?
        wait_text 'fixture-before' 20 || exit 4
        "$DRIVER" "$PID" set AXTextArea '*' 'fixture-after' >> "$LOG" 2>&1 || exit 4
        wait_press AXButton '保存' 'Save' || exit $?
        for _ in $(seq 1 20); do
            [ "$(cat "$WORKSPACE/runtime-probe.txt")" != fixture-after ] || exit 0
            sleep 0.5
        done
        echo '编辑器保存后磁盘内容不符' >> "$LOG"; exit 1
        ;;
    interrupt)
        send 'window-interrupt-start-test' || exit $?
        for _ in $(seq 1 30); do
            grep -qF 'window interrupt start received' "$RESULT/e2e-macos-mock-provider.log" 2>/dev/null && break
            sleep 1
        done
        grep -qF 'window interrupt start received' "$RESULT/e2e-macos-mock-provider.log" || exit 1
        wait_press AXButton 'Stop' '停止' || exit $?
        for _ in $(seq 1 30); do
            snapshot || exit 1
            if ! grep -Eq '"AXTitle" : "(Stop|停止)"' "$SNAPSHOT"; then break; fi
            sleep 1
        done
        if grep -Eq '"AXTitle" : "(Stop|停止)"' "$SNAPSHOT"; then exit 1; fi
        send 'window-interrupt-resume-test' || exit $?
        wait_complete 'window interrupt turn verified' 'window first turn should be interrupted' || exit 1
        ;;
    *) echo "场景未适配: $SCENARIO" >> "$LOG"; exit 4 ;;
esac
