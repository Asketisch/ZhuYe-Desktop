// 只读取被测进程的窗口子树。所有断言以退出码返回，不导出正文、输入框或菜单快照。
import ApplicationServices
import Foundation

func fail(_ message: String, _ code: Int32 = 1) -> Never {
    fputs("\(message)\n", stderr)
    exit(code)
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func text(_ element: AXUIElement, _ name: String) -> String? {
    attribute(element, name) as? String
}

func matches(_ element: AXUIElement, _ names: [String]) -> Bool {
    ["AXIdentifier", "AXTitle", "AXDescription", "AXHelp", "AXPlaceholderValue"].contains {
        guard let value = text(element, $0) else { return false }
        return names.contains(value)
    }
}

func canPress(_ element: AXUIElement) -> Bool {
    var actions: CFArray?
    return AXUIElementCopyActionNames(element, &actions) == .success &&
        (actions as? [String])?.contains(kAXPressAction) == true &&
        attribute(element, "AXEnabled") as? Bool != false
}

func press(_ candidates: [AXUIElement]) -> Never {
    let enabled = candidates.filter(canPress)
    guard enabled.count == 1, let target = enabled.first else {
        fail("GPUI AX 操作没有唯一可按控件", 4)
    }
    // 一旦执行过有副作用的动作，不因回执超时重复执行。
    guard AXUIElementPerformAction(target, kAXPressAction as CFString) == .success else {
        fail("GPUI AXPress 失败", 5)
    }
    exit(0)
}

let args = CommandLine.arguments
guard ProcessInfo.processInfo.environment["E2E_ISOLATED_GUI"] == "1" else {
    fail("仅允许在隔离图形会话运行", 3)
}
guard AXIsProcessTrusted() else { fail("缺少预先配置的辅助功能权限", 3) }
if args.count == 2 && args[1] == "trusted" { exit(0) }
guard args.count >= 3, let pid = Int32(args[1]), pid > 1 else { fail("缺少被测应用 PID 或动作", 2) }
let app = AXUIElementCreateApplication(pid)
AXUIElementSetMessagingTimeout(app, 1)
guard let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement], !windows.isEmpty else {
    fail("进程未暴露 AX 窗口", 4)
}
var pending = windows.filter { attribute($0, "AXMinimized") as? Bool != true }
var elements: [AXUIElement] = []
while let node = pending.popLast() {
    var owner: pid_t = 0
    guard elements.count < 10000, AXUIElementGetPid(node, &owner) == .success, owner == pid else {
        fail("窗口子树不可用或已变化", 4)
    }
    if attribute(node, "AXHidden") as? Bool == true { continue }
    elements.append(node)
    if let children = attribute(node, kAXChildrenAttribute) as? [AXUIElement] {
        pending.append(contentsOf: children)
    }
}

// GPUI 的调试选择器不一定经系统 AX 桥暴露。要求具备实际角色、可写值和可操作控件。
func composer() -> AXUIElement {
    let inputs = elements.filter {
        let role = text($0, "AXRole")
        return role == "AXTextArea" || (role == "AXTextField" && matches($0, ["Ask ZhuYe anything…", "有什么可以帮你？"]))
    }
    var writable = DarwinBoolean(false)
    guard inputs.count == 1, let field = inputs.first,
          attribute(field, "AXEnabled") as? Bool != false,
          AXUIElementIsAttributeSettable(field, kAXValueAttribute as CFString, &writable) == .success,
          writable.boolValue else { fail("GPUI AX 未暴露唯一可写输入框", 4) }
    return field
}

let commands = [
    "send": ["comp-send-btn", "Send", "发送"],
    "stop": ["comp-stop", "Stop", "停止"],
    "deny": ["takeover-deny", "Deny", "拒绝"],
    "allow": ["takeover-allow-once", "Approve", "允许本次"],
    "new": ["sb-new-chat", "New chat", "新建对话"],
]
func controls(_ name: String) -> [AXUIElement] {
    guard let labels = commands[name] else { fail("未登记的 AX 操作", 2) }
    let identified = elements.filter { text($0, "AXIdentifier") == labels[0] }
    return identified.isEmpty ? elements.filter { matches($0, labels) } : identified
}

let action = args[2]
let value = args.count > 3 ? args[3] : ""
switch action {
case "probe":
    _ = composer()
    guard !controls("send").isEmpty else { fail("GPUI AX 未暴露发送控件", 4) }
case "set" where !value.isEmpty:
    let input = composer()
    guard AXUIElementSetAttributeValue(input, kAXValueAttribute as CFString, value as CFString) == .success else {
        fail("输入框不接受 AXValue", 5)
    }
case "value-is":
    guard text(composer(), "AXValue") == value else { exit(4) }
case "press":
    press(controls(value))
case "idle":
    guard text(composer(), "AXValue") == "", controls("stop").isEmpty,
          !controls("send").isEmpty else { exit(4) }
case "session" where args.count == 5 && !value.isEmpty && !args[4].isEmpty:
    let row = elements.filter { text($0, "AXIdentifier") == "sb-sess-\(value)" }
    if !row.isEmpty { press(row) }
    // 同一会话可能出现在工作区和全部列表。仅接受精确标题的可按行。
    let rows = elements.filter {
        ["AXRow", "AXButton", "AXCheckBox", "AXGroup"].contains(text($0, "AXRole") ?? "") &&
            matches($0, [args[4]]) && canPress($0)
    }
    press(Array(rows.prefix(1)))
case "visible", "absent":
    guard !value.isEmpty else { fail("缺少窗口断言标记", 2) }
    let labels = elements.filter { text($0, "AXRole") == "AXStaticText" }
    guard !labels.isEmpty else { fail("GPUI AX 未暴露可读文本", 4) }
    let found = labels.contains { label in
        ["AXValue", "AXTitle", "AXDescription"].contains { text(label, $0)?.contains(value) == true }
    }
    guard found == (action == "visible") else { exit(4) }
default:
    fail("无效的窗口动作", 2)
}
