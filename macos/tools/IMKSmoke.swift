// Local IMK integration test. It sends events only to this process's own
// NSTextInputContext. No event taps, global posts or Accessibility permission.
import AppKit
import Carbon

private let xiaoqiu = "local.leisheng.inputmethod.Xiaoqiu.Hans"
private let keyCodes: [Character: UInt16] = [
    "a":0, "s":1, "d":2, "f":3, "h":4, "g":5, "z":6, "x":7, "c":8, "v":9,
    "b":11, "q":12, "w":13, "e":14, "r":15, "y":16, "t":17, "1":18, "2":19, "3":20,
    "4":21, "5":23, "=":24, "-":27, "o":31, "u":32, "i":34, "p":35, "l":37, "j":38,
    "'":39, "k":40, "n":45, "m":46, " ":49, "↓":125, "↑":126, "←":123, "→":124, "⎋":53
]

private func identifier(_ source: TISInputSource) -> String {
    guard let ptr = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else { return "" }
    return Unmanaged<CFString>.fromOpaque(ptr).takeUnretainedValue() as String
}

private func current() -> String {
    guard let src = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue() else { return "" }
    return identifier(src)
}

private func waitFor(_ seconds: TimeInterval, until condition: () -> Bool = { false }) -> Bool {
    let deadline = ProcessInfo.processInfo.systemUptime + seconds
    while !condition(), ProcessInfo.processInfo.systemUptime < deadline {
        if let event = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.015), inMode: .default, dequeue: true) {
            NSApp.sendEvent(event)
        }
    }
    return condition()
}

private final class Smoke: NSObject, NSApplicationDelegate {
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 460, height: 108),
                                  styleMask: [.titled], backing: .buffered, defer: true)
    private let editor = NSTextView()
    private var restored = true
    private var keyboardBefore: TISInputSource?

    func applicationDidFinishLaunching(_ note: Notification) {
        let args = CommandLine.arguments
        let raw = args.count > 1 ? args[1] : "nihao"
        let expected = args.count > 2 ? args[2] : raw == "nihao" ? "你好" : "我今天不想去上学"
        guard !raw.isEmpty && raw.count <= 100 && raw.allSatisfy({ keyCodes[$0] != nil }) else {
            print("用法 IMKSmoke [拼音] [预期文字]")
            exit(2)
        }
        editor.frame = window.contentView!.bounds
        editor.isRichText = false
        editor.isAutomaticTextReplacementEnabled = false
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticSpellingCorrectionEnabled = false
        editor.textContainerInset = NSSize(width: 16, height: 18)
        editor.font = .systemFont(ofSize: 21)
        window.title = "小秋拼音输入法 · 输入测试"
        window.contentView?.addSubview(editor)
        window.center()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(editor)
        NSApp.activate(ignoringOtherApps: true)
        Timer.scheduledTimer(withTimeInterval: 0.35,repeats:false) { _ in
            let passed = self.exercise(raw: raw, expected: expected)
            self.restore()
            self.window.orderOut(nil)
            print(passed && self.restored ? "IMK PASS" : "IMK FAIL")
            exit(passed && self.restored ? 0 : 1)
        }
    }

    private func restore() {
        guard let old = keyboardBefore else { return }
        keyboardBefore = nil
        let oldID = identifier(old)
        if current() == xiaoqiu && oldID != xiaoqiu {
            let status = TISSelectInputSource(old)
            restored = status == noErr && waitFor(2) { current() == oldID }
            print("restore=\(status) current=\(current())")
        }
    }

    func applicationWillTerminate(_ notification: Notification) { restore() }

    private func exercise(raw: String, expected: String) -> Bool {
        guard waitFor(3, until: { NSApp.isActive && window.isKeyWindow && window.firstResponder === editor }),
              let context = editor.inputContext else {
            print("无法获取当前测试窗口的输入焦点")
            return false
        }
        guard let old = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(), !identifier(old).isEmpty else {
            print("无法保存当前输入源")
            return false
        }
        print("previous=\(identifier(old))")
        let filter = [kTISPropertyInputSourceID as String: xiaoqiu] as CFDictionary
        guard let list = TISCreateInputSourceList(filter, false)?.takeRetainedValue() as? [TISInputSource],
              let target = list.first else {
            print("小秋拼音输入法未启用")
            return false
        }
        keyboardBefore = old
        let status = TISSelectInputSource(target)
        guard status == noErr && waitFor(3, until: { current() == xiaoqiu }) else {
            print("select=\(status) current=\(current())")
            return false
        }
        _ = waitFor(0.35)
        print("selected=\(current()) inputContext=\(context.selectedKeyboardInputSource ?? "-")")
        editor.string = ""
        editor.setSelectedRange(NSRange(location: 0, length: 0))
        var sawMarked = false
        // Grid checks supply the final numeric key or space explicitly.
        let sequence = raw.contains("↓") ? raw : raw + " "
        for (index, ch) in sequence.enumerated() {
            guard window.isKeyWindow, window.firstResponder === editor, current() == xiaoqiu, let keyCode = keyCodes[ch],
                  let key = CGEvent(keyboardEventSource: nil, virtualKey: keyCode, keyDown: true) else {
                print("输入焦点或输入源已改变，停止测试")
                return false
            }
            // Only real key-backed events enter IMK. Deliver to this view's
            // input context directly, never to the system event stream.
            key.flags = []
            guard let event = NSEvent(cgEvent: key) else { return false }
            let handled = context.handleEvent(event)
            _ = waitFor(ch == " " ? 0.15 : 0.070)
            sawMarked = sawMarked || editor.hasMarkedText()
            print("key=\(keyCode) handled=\(handled) marked=\(editor.hasMarkedText()) text=\(editor.string)")
            if raw.contains("↓") && index < sequence.count - 1 && (!handled || !editor.hasMarkedText()) {
                print("候选确认前发生了意外上屏或按键被放行")
                return false
            }
        }
        return sawMarked && !editor.hasMarkedText() && editor.string == expected
    }
}

let app = NSApplication.shared
private let smoke = Smoke()
app.setActivationPolicy(.regular)
app.delegate = smoke
app.run()
