// 只报告被测进程实际显示的主窗口，窗口编号用于定向截图。
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]) else {
    fputs("需要被测应用 PID\n", stderr)
    exit(2)
}

let windows = CGWindowListCopyWindowInfo(
    [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
) as? [[String: Any]] ?? []
for window in windows {
    guard window[kCGWindowOwnerPID as String] as? Int32 == pid,
          let number = window[kCGWindowNumber as String] as? Int,
          let bounds = window[kCGWindowBounds as String] as? [String: Any],
          let width = bounds["Width"] as? Double, width >= 800,
          let height = bounds["Height"] as? Double, height >= 600 else { continue }
    print("window=\(number) pid=\(pid) width=\(Int(width)) height=\(Int(height))")
    exit(0)
}
fputs("未找到被测进程不小于 800×600 的在屏主窗口\n", stderr)
exit(1)
