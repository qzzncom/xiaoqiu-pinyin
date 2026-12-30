import Foundation
import Carbon

private let bundleID = "local.leisheng.inputmethod.Xiaoqiu"
private let modeID = bundleID + ".Hans"

private func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

private func check(_ status: OSStatus, _ action: String) {
    if status != noErr { fail("\(action) 失败，TIS 状态码 \(status)") }
}

private func property(_ source: TISInputSource, _ key: CFString) -> AnyObject? {
    guard let pointer = TISGetInputSourceProperty(source, key) else { return nil }
    return Unmanaged<AnyObject>.fromOpaque(pointer).takeUnretainedValue()
}

private func source(_ id: String, all: Bool = true) -> TISInputSource? {
    let filter = [kTISPropertyInputSourceID as String: id] as CFDictionary
    guard let list = TISCreateInputSourceList(filter, all)?.takeRetainedValue() else { return nil }
    return (list as? [TISInputSource])?.first
}

private func current() -> String {
    guard let src = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue() else { return "" }
    return property(src, kTISPropertyInputSourceID) as? String ?? ""
}

private func enabled(_ id: String) -> Bool {
    guard let src = source(id) else { return false }
    return property(src, kTISPropertyInputSourceIsEnabled) as? Bool == true
}

private func verify(_ message: String, _ condition: () -> Bool) {
    for _ in 0..<25 {
        if condition() { return }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
    }
    if !condition() { fail(message) }
}

private func report() {
    print("current=\(current())")
    for id in [bundleID, modeID] {
        guard let src = source(id) else {
            print("\(id) registered=false")
            continue
        }
        let name = property(src, kTISPropertyLocalizedName) as? String ?? "-"
        let selectable = property(src, kTISPropertyInputSourceIsSelectCapable) as? Bool == true
        print("\(id) registered=true enabled=\(enabled(id)) selectable=\(selectable) name=\(name)")
    }
}

private func select(_ id: String) {
    guard let src = source(id, all: false) else { fail("输入源未启用 \(id)") }
    check(TISSelectInputSource(src), "选择 \(id)")
    verify("系统尚未切换至 \(id)，当前为 \(current())") { current() == id }
}

let args = CommandLine.arguments
switch args.dropFirst().first ?? "status" {
case "current":
    print(current())
    exit(0)
case "status":
    break
case "register" where args.count == 3:
    let path = URL(fileURLWithPath: args[2], isDirectory: true).standardizedFileURL
    guard let bundle = Bundle(url: path), bundle.bundleIdentifier == bundleID,
          bundle.executableURL != nil else { fail("请指定已安装的 小秋拼音输入法.app") }
    check(TISRegisterInputSource(path as CFURL), "注册小秋拼音输入法")
    verify("系统尚未列出小秋拼音输入法，可能需要退出登录后重新登录。") { source(modeID) != nil }
case "enable":
    for id in [bundleID, modeID] {
        guard let src = source(id) else { continue }
        if property(src, kTISPropertyInputSourceIsEnableCapable) as? Bool == true {
            check(TISEnableInputSource(src), "启用 \(id)")
        }
    }
    verify("系统尚未启用小秋拼音输入法") { enabled(modeID) && source(modeID, all: false) != nil }
case "select":
    select(modeID)
case "restore" where args.count == 3:
    select(args[2])
case "disable":
    for id in [modeID, bundleID] where enabled(id) {
        if let src = source(id) { check(TISDisableInputSource(src), "停用 \(id)") }
    }
    verify("请先切换到其他输入法") { !enabled(modeID) }
default:
    fail("用法 xiaoqiu-source status | current | register <小秋拼音输入法.app> | enable | select | restore <ID> | disable")
}
report()
