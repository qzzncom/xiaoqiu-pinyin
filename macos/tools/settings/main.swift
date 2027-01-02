import AppKit

// A single-window entry point to the same form, usable without switching IMEs.
// This executable does not link the input engine or open a model session.
let xiaoqiuDataDirectory = FileManager.default.homeDirectoryForCurrentUser
    .appendingPathComponent("Library/Application Support/Xiaoqiu", isDirectory: true)

@MainActor
func openLexiconManager() { LexiconManager.show() }

@MainActor
func openWritingSettings() { WritingSettings.show() }

final class SettingsApp: NSObject, NSApplicationDelegate {
    private let manager = Bundle.main.bundleIdentifier?.hasSuffix(".Lexicon") == true
    private var contextEnabled: Bool {
        UserDefaults(suiteName: "local.leisheng.inputmethod.Xiaoqiu")?
            .bool(forKey: "disableContextReview") != true
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        do {
            try FileManager.default.createDirectory(at: xiaoqiuDataDirectory,
                withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        } catch {
            NSAlert(error: error).runModal()
            NSApp.terminate(nil)
            return
        }
        let bar = NSMenu()
        let appMenu = NSMenu()
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = appMenu
        appMenu.addItem(withTitle: "关于小秋拼音输入法…", action: #selector(showCredits), keyEquivalent: "").target = self
        appMenu.addItem(withTitle: "词库管理…", action: #selector(showLexicon), keyEquivalent: "l").target = self
        appMenu.addItem(withTitle: "智能选词学习…", action: #selector(showLearning), keyEquivalent: "").target = self
        appMenu.addItem(withTitle: "个人写作模型…", action: #selector(showWriting), keyEquivalent: "").target = self
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: manager ? "退出小秋词库管理" : "退出小秋拼音设置", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: "编辑")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = edit
        edit.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "复制", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        NSApp.mainMenu = bar
        if CommandLine.arguments.contains("--writing") { openWritingSettings() }
        else if CommandLine.arguments.contains("--learning") { LearningSettings.show() }
        else if manager { openLexiconManager() }
        else { ReviewSettings.show(contextEnabled: contextEnabled) }
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        ReviewSettings.current?.updateDependency(contextEnabled)
    }

    @MainActor @objc private func showCredits() { XiaoqiuCredits.shared.show() }
    @MainActor @objc private func showLexicon() { openLexiconManager() }
    @MainActor @objc private func showWriting() { openWritingSettings() }
    @MainActor @objc private func showLearning() { LearningSettings.show() }

    @MainActor func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        LexiconManager.busy || WritingSettings.busy ? .terminateCancel : .terminateNow
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

let application = NSApplication.shared
let delegate = SettingsApp()
application.setActivationPolicy(.regular)
application.delegate = delegate
withExtendedLifetime(delegate) { application.run() }
