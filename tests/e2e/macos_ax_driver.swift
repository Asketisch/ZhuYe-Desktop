// macOS 辅助功能驱动：只访问指定应用进程，不使用浏览器内部接口。
import AppKit
import ApplicationServices
import Foundation

func fail(_ message: String, _ code: Int32 = 1) -> Never {
    fputs("\(message)\n", stderr)
    exit(code)
}
func stringAttribute(_ element: AXUIElement, _ name: String) -> String? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value as? String
}
func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var pending = [root]
    var result: [AXUIElement] = []
    while let element = pending.popLast(), result.count < 10000 {
        result.append(element)
        var value: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &value) == .success,
           let children = value as? [AXUIElement] {
            pending.append(contentsOf: children.reversed())
        }
    }
    return result
}
let args = CommandLine.arguments
guard args.count >= 3, let pid = Int32(args[1]) else {
    fail("用法: macos_ax_driver <pid> <snapshot|press|press-first|press-containing-first|set|enter|key|key-global|resize> [role] [name] [value]", 2)
}
guard AXIsProcessTrusted() else { fail("缺少辅助功能权限", 3) }
let app = AXUIElementCreateApplication(pid)
let action = args[2]
var windowsValue: CFTypeRef?
guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &windowsValue) == .success,
      let windows = windowsValue as? [AXUIElement], !windows.isEmpty else { fail("应用窗口不可访问", 4) }
// 只遍历应用窗口，不采集系统菜单中的最近文稿。
var elements = windows.flatMap(descendants)
if action == "snapshot", args.count == 4 {
    guard let region = elements.first(where: {
        stringAttribute($0, "AXRole") == "AXGroup" &&
        [stringAttribute($0, "AXTitle"), stringAttribute($0, "AXDescription")].contains(args[3])
    }) else { fail("窗口区域不可访问", 4) }
    elements = descendants(region)
}
if action == "snapshot" {
    let lines: [[String: String]] = elements.map { element in
        var row: [String: String] = [:]
        for key in ["AXRole", "AXTitle", "AXDescription", "AXIdentifier", "AXDOMIdentifier", "AXPlaceholderValue", "AXValue"] {
            if let value = stringAttribute(element, key), !value.isEmpty { row[key] = value }
        }
        return row
    }
    let data = try JSONSerialization.data(withJSONObject: lines, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(data)
    exit(0)
}
if action == "other-session" {
    guard let sidebar = elements.first(where: {
        stringAttribute($0, "AXRole") == "AXGroup" &&
        ["Sessions", "会话"].contains(stringAttribute($0, "AXTitle") ?? "")
    }) else { fail("找不到会话侧栏", 4) }
    let alternatives = descendants(sidebar).filter { element in
        guard stringAttribute(element, "AXRole") == "AXCheckBox",
              let title = stringAttribute(element, "AXTitle"), !title.isEmpty else { return false }
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &value) == .success else { return false }
        return (value as? NSNumber)?.intValue == 0
    }
    // 两个隔离会话，工作区与所有会话会分别显示同一条记录。
    guard let target = alternatives.first, Set(alternatives.compactMap { stringAttribute($0, "AXTitle") }).count == 1 else {
        fail("未能在侧栏唯一定位另一个会话", 4)
    }
    guard AXUIElementPerformAction(target, kAXPressAction as CFString) == .success else { fail("切换会话失败") }
    exit(0)
}
// ── 组合键注入（v1.14 快捷键 E2E）────────────────────────────────────
// macOS 虚拟键码（kVK_*）;按名查表,未收录的键名直接报用法错。
func virtualKeyCode(_ name: String) -> CGKeyCode? {
    switch name.lowercased() {
    case "a": return 0
    case "s": return 1
    case "b": return 11
    case "comma", ",": return 43
    case "i": return 34
    case "k": return 40
    case "n": return 45
    case "p": return 35
    case "r": return 15
    case "m": return 46
    case "u": return 32
    case "return", "enter": return 36
    case "escape", "esc": return 53
    case "space": return 49
    case "grave", "`": return 50
    case "backslash", "\\": return 42
    default: return nil
    }
}
/// 组合键:keystroke = "<key>[+cmd][+shift][+alt][+ctrl]"(如 "k+cmd"、"comma+cmd")。
/// 先激活被测应用再 postToPid,与 enter 动作同一路径 —— 事件直达目标进程,
/// 不要求它一定是前台应用,但原生菜单 accelerator 需要 key window。
func postKeyCombo(pid: pid_t, keystroke: String, global: Bool) -> Never {
    let parts = keystroke.split(separator: "+").map(String.init)
    guard let keyName = parts.first, let keyCode = virtualKeyCode(keyName) else {
        fail("未知键名: \(keystroke)", 2)
    }
    var flags: CGEventFlags = []
    for modifier in parts.dropFirst() {
        switch modifier.lowercased() {
        case "cmd", "command", "meta": flags.insert(.maskCommand)
        case "shift": flags.insert(.maskShift)
        case "alt", "option", "opt": flags.insert(.maskAlternate)
        case "ctrl", "control": flags.insert(.maskControl)
        default: fail("未知修饰键: \(modifier)", 2)
        }
    }
    guard NSRunningApplication(processIdentifier: pid)?.activate(options: []) == true else {
        fail("无法激活被测窗口", 4)
    }
    Thread.sleep(forTimeInterval: 0.15)
    let source = CGEventSource(stateID: .hidSystemState)
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: down) else {
            fail("无法生成按键事件")
        }
        event.flags = flags
        // 统一走全局 HID 层(应用已激活,按键落到其 key window)。实测
        // postToPid 对部分组合键(⌘I)会被 WKWebView 吞掉,⌘K 却正常 ——
        // 逐键排查不可维护,组合键一律走全局层(与 System Events
        // keystroke 同语义)。
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.05)
    }
    // 0.5s 稳定等待:连续组合键之间(如 Esc 关弹窗后紧跟下一个组合键)
    // 需要给浮层卸载/焦点恢复留窗口,实测 0.1s 会被吞键。
    Thread.sleep(forTimeInterval: 0.5)
    exit(0)
}
if action == "key" || action == "key-global" {
    guard args.count == 4 else { fail("key 缺少 keystroke(如 k+cmd)", 2) }
    postKeyCombo(pid: pid, keystroke: args[3], global: action == "key-global") // global 与 key 等价(见 post 路径注释)
}
// ── 窗口缩放:resize <宽> <高> —— 设 AXWindow 的 kAXSizeAttribute。
// 快捷键场景先放大窗口,避开 useResponsiveShell 的窄窗自动折叠
// (⌘I 开 dock 会被立即收回,表现为「未翻转」)。
if action == "resize" {
    guard args.count == 5, let w = Double(args[3]), let h = Double(args[4]) else {
        fail("resize 需要 <宽> <高>", 2)
    }
    guard let window = windows.first else { fail("应用窗口不可访问", 4) }
    var size = CGSize(width: w, height: h)
    guard let sizeValue = AXValueCreate(.cgSize, &size),
          AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, sizeValue) == .success else {
        fail("设置窗口尺寸失败", 5)
    }
    exit(0)
}
// 注意:**没有**按名按压菜单栏项的动作 —— 按 pid 的 AX 菜单栏子树
// 不完整(实测仅系统 Apple 菜单可遍历,应用自身菜单 children 为空,与
// 前台化无关)。原生菜单 accelerator 的验证走 `key` 组合键(⌘, 等),
// 菜单点击与组合键触发的是同一条「menu-* 事件 → 前端动作」链。
guard args.count >= 5 else { fail("缺少 role 或 name", 2) }
let role = args[3]
let name = args[4]
let matches = elements.filter { element in
    guard stringAttribute(element, "AXRole") == role else { return false }
    if name == "*" { return true }
    let keys = ["AXTitle", "AXDescription", "AXIdentifier", "AXDOMIdentifier", "AXPlaceholderValue"]
    if action == "press-containing-first" {
        return descendants(element).contains { child in
            (keys + ["AXValue"]).contains { stringAttribute(child, $0)?.contains(name) == true }
        }
    }
    return keys.contains { stringAttribute(element, $0) == name }
}
let allowFirst = action == "press-first" || action == "press-containing-first"
guard (allowFirst ? !matches.isEmpty : matches.count == 1), let element = matches.first else {
    fail("控件匹配数量为 \(matches.count)，无法定位: role=\(role) name=\(name)", 4)
}
if action == "press" || allowFirst {
    var enabled: CFTypeRef?
    if AXUIElementCopyAttributeValue(element, kAXEnabledAttribute as CFString, &enabled) == .success,
       let isEnabled = enabled as? Bool, !isEnabled { fail("控件尚未启用", 4) }
    let result = AXUIElementPerformAction(element, kAXPressAction as CFString)
    guard result == .success else { fail("AXPress 失败: \(result.rawValue)", 5) }
} else if action == "value-is" {
    guard args.count == 6, stringAttribute(element, "AXValue") == args[5] else { exit(4) }
} else if action == "enter" {
    let focused = AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    guard focused == .success else { fail("控件无法获得焦点", 4) }
    guard NSRunningApplication(processIdentifier: pid)?.activate(options: []) == true else { fail("无法激活被测窗口", 4) }
    Thread.sleep(forTimeInterval: 0.15)
    let source = CGEventSource(stateID: .hidSystemState)
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: 36, keyDown: down) else {
            fail("无法生成回车事件")
        }
        event.flags = []
        event.keyboardSetUnicodeString(stringLength: 1, unicodeString: [13])
        event.postToPid(pid)
        Thread.sleep(forTimeInterval: 0.05)
    }
} else if action == "set" {
    guard args.count == 6 else { fail("set 缺少值", 2) }
    _ = AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    let result = AXUIElementSetAttributeValue(element, kAXValueAttribute as CFString, args[5] as CFTypeRef)
    guard result == .success else { fail("设置 AXValue 失败: \(result.rawValue)", 5) }
} else {
    fail("未知动作: \(action)", 2)
}
