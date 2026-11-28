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
    fail("用法: macos_ax_driver <pid> <snapshot|press|press-first|press-containing-first|set> [role] [name] [value]", 2)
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
