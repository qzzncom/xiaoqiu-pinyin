import AppKit

// Both the input method and the standalone settings app use the IME domain.
enum InputDefaults {
    private static let domain = "local.leisheng.inputmethod.Xiaoqiu"
    static let shared = Bundle.main.bundleIdentifier == domain
        ? UserDefaults.standard : UserDefaults(suiteName: domain) ?? .standard
}

// An absent key reads as zero so existing installations retain exact input.
enum FuzzyPreferences {
    private static let defaults = InputDefaults.shared
    private static let key = "fuzzyPairs"

    static var mask: UInt32 {
        get { UInt32(defaults.integer(forKey: key) & 0xff) }
        set { defaults.set(Int(newValue & 0xff), forKey: key) }
    }
}

// Independent of the model form. IMK can open just this panel without
// instantiating the review settings or reading either model configuration.
@MainActor
final class FuzzySettings: NSObject, NSWindowDelegate {
    private static var current: FuzzySettings?
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 430, height: 512),
                                  styleMask: [.titled, .closable], backing: .buffered, defer: true)
    private var toggles: [NSSwitch] = []
    private var groupButtons: [NSButton] = []

    static func show() {
        let panel = current ?? FuzzySettings()
        current = panel
        panel.refresh()
        NSApp.activate(ignoringOtherApps: true)
        panel.window.makeKeyAndOrderFront(nil)
    }

    private override init() {
        super.init()
        window.title = "模糊音"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        buildForm()
    }

    func windowWillClose(_ notification: Notification) { Self.current = nil }
    func windowDidBecomeKey(_ notification: Notification) { refresh() }

    private func refresh() {
        let mask = Int(FuzzyPreferences.mask)
        for toggle in toggles {
            toggle.state = mask & toggle.tag == 0 ? .off : .on
        }
        for button in groupButtons {
            let selected = mask & button.tag
            button.isEnabled = button.action == #selector(selectGroup(_:)) ? selected != button.tag : selected != 0
        }
    }

    private func set(_ bits: Int, enabled: Bool) {
        // Re-read the current value so an edit preserves changes in the
        // other process, even if both windows were left open.
        let mask = FuzzyPreferences.mask
        FuzzyPreferences.mask = enabled ? mask | UInt32(bits) : mask & ~UInt32(bits)
        refresh()
    }

    @objc private func changePair(_ sender: NSSwitch) { set(sender.tag, enabled: sender.state == .on) }
    @objc private func selectGroup(_ sender: NSButton) { set(sender.tag, enabled: true) }
    @objc private func clearGroup(_ sender: NSButton) { set(sender.tag, enabled: false) }
    @objc private func close() { window.close() }

    private final class Form: NSView { override var isFlipped: Bool { true } }

    private func buildForm() {
        let view = Form(frame: window.contentView!.bounds)
        window.contentView = view
        func label(_ text: String, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, heading: Bool = false, hint: Bool = false) {
            let field = NSTextField(labelWithString: text)
            field.font = .systemFont(ofSize: heading ? 15 : hint ? 12 : 14, weight: heading ? .semibold : .regular)
            field.textColor = hint ? .secondaryLabelColor : .labelColor
            field.frame = NSRect(x: x, y: y, width: width, height: 22)
            view.addSubview(field)
        }
        func group(_ name: String, _ y: CGFloat, _ pairs: [(bit: Int, title: String, example: String)]) {
            label(name, 24, y, 196, heading: true)
            let bits = pairs.reduce(0) { $0 | (1 << $1.bit) }
            for (title, action, x) in [("全选", #selector(selectGroup(_:)), 287), ("全关", #selector(clearGroup(_:)), 349)] {
                let button = NSButton(title: title, target: self, action: action)
                button.bezelStyle = .rounded
                button.controlSize = .small
                button.frame = NSRect(x: CGFloat(x), y: y - 4, width: 58, height: 28)
                button.tag = bits
                button.setAccessibilityLabel(title + name)
                view.addSubview(button)
                groupButtons.append(button)
            }
            for (i, pair) in pairs.enumerated() {
                let row = y + 36 + CGFloat(i) * 38
                label(pair.title, 26, row, 112)
                label(pair.example, 154, row + 2, 190, hint: true)
                let toggle = NSSwitch(frame: NSRect(x: 357, y: row - 3, width: 44, height: 24))
                toggle.setAccessibilityLabel(pair.title)
                toggle.setAccessibilityHelp(pair.example)
                toggle.tag = 1 << pair.bit
                toggle.target = self
                toggle.action = #selector(changePair(_:))
                view.addSubview(toggle)
                toggles.append(toggle)
            }
        }
        label("每对读音可单独开启，输入任一种拼法都能看到两种读音的候选。", 24, 16, 390, hint: true)
        // Bit numbers are the stable xq_set_fuzzy ABI, independent of row order.
        group("平翘舌", 54, [
            (0, "z / zh", "早 zao    找 zhao"),
            (1, "c / ch", "草 cao    炒 chao"),
            (2, "s / sh", "四 si    是 shi")
        ])
        group("前后鼻音", 226, [
            (3, "an / ang", "班 ban    帮 bang"),
            (4, "en / eng", "真 zhen    争 zheng"),
            (5, "in / ing", "心 xin    星 xing"),
            (6, "ian / iang", "先 xian    香 xiang"),
            (7, "uan / uang", "关 guan    光 guang")
        ])
        for y: CGFloat in [205, 448] {
            let divider = NSBox()
            divider.boxType = .separator
            divider.frame = NSRect(x: 24, y: y, width: 382, height: 1)
            view.addSubview(divider)
        }
        label("自动保存，从下一串拼音开始生效。", 24, 473, 280, hint: true)
        let done = NSButton(title: "完成", target: self, action: #selector(close))
        done.bezelStyle = .rounded
        done.keyEquivalent = "\r"
        done.frame = NSRect(x: 322, y: 465, width: 86, height: 32)
        view.addSubview(done)
    }
}

// Keep the two opt-ins independent, including upgrades from Clef-only settings.
struct QwenPreferences: Codable, Equatable {
    var enabled = false
    private static var file: URL { xiaoqiuDataDirectory.appendingPathComponent("qwen3.json") }

    static func read() throws -> Self {
        do {
            return try JSONDecoder().decode(Self.self, from: Data(contentsOf: file))
        } catch CocoaError.fileReadNoSuchFile {
            return Self()
        }
    }

    func write() throws {
        try JSONEncoder().encode(self).write(to: Self.file, options: .atomic)
    }
}

struct ClefPreferences: Codable, Equatable {
    var enabled = false
    var port = 18246
    var timeout = 5
    var confidence = 0.95
    var onlyLoaded = true
    var scope = Scope.ambiguous

    enum Scope: String, Codable { case ambiguous, all }
    static let ports = 1024...65535
    static let timeouts = 1...60
    static let confidences = 0.5...1.0
    private static var file: URL { xiaoqiuDataDirectory.appendingPathComponent("clef.json") }

    private func validated() throws -> Self {
        guard Self.ports.contains(port), Self.timeouts.contains(timeout),
              Self.confidences.contains(confidence) else { throw CocoaError(.fileReadCorruptFile) }
        return self
    }

    static func read() throws -> Self {
        do {
            return try JSONDecoder().decode(Self.self, from: Data(contentsOf: file)).validated()
        } catch CocoaError.fileReadNoSuchFile {
            return Self()
        }
    }

    func write() throws {
        try JSONEncoder().encode(validated()).write(to: Self.file, options: .atomic)
    }
}

// A connection test must never follow a redirect to another endpoint or host.
private final class ClefHealthProbe: NSObject, URLSessionTaskDelegate {
    private struct Health: Decodable {
        let status, model: String
        let busy, loaded: Bool
    }

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func check(port: Int) async throws -> String {
        guard ClefPreferences.ports.contains(port),
              let url = URL(string: "http://127.0.0.1:\(port)/health") else { throw URLError(.badURL) }
        let config = URLSessionConfiguration.ephemeral
        config.connectionProxyDictionary = [:]
        config.httpShouldSetCookies = false
        config.urlCredentialStorage = nil
        config.timeoutIntervalForResource = 3
        let session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (bytes, response) = try await session.bytes(from: url)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        var data = Data()
        for try await byte in bytes {
            guard data.count < 16384 else { throw URLError(.badServerResponse) }
            data.append(byte)
        }
        let state = try JSONDecoder().decode(Health.self, from: data)
        guard state.model == "text-decide-clef-2-4bit", state.status == "ready" else {
            throw URLError(.badServerResponse)
        }
        if state.busy { return state.loaded ? "已连接，模型已加载，服务正忙。" : "已连接，模型尚未加载完成，服务正忙。" }
        return state.loaded ? "已连接，模型已加载。" : "已连接，模型未加载。"
    }
}

@MainActor
final class ReviewSettings: NSObject, NSWindowDelegate, NSTextFieldDelegate {
    private(set) static var current: ReviewSettings?
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 548, height: 658),
                                  styleMask: [.titled, .closable], backing: .buffered, defer: true)
    private let qwen = NSSwitch()
    private var savedQwen: QwenPreferences?
    private var savedClef: ClefPreferences?
    private let enabled = NSSwitch()
    private let dependency = NSTextField(labelWithString: "")
    private let scope = NSPopUpButton(frame: .zero, pullsDown: false)
    private let confidence = NSSlider(value: 0.95, minValue: 0.5, maxValue: 1, target: nil, action: nil)
    private let percentage = NSTextField(labelWithString: "")
    private let onlyLoaded = NSButton(checkboxWithTitle: "仅在模型已加载时请求", target: nil, action: nil)
    private let port = NSTextField()
    private let timeout = NSTextField()
    private let test = NSButton(title: "测试连接", target: nil, action: nil)
    private let status = NSTextField(labelWithString: "")
    private let feedback = NSTextField(labelWithString: "")
    private var probe: Task<Void, Never>?
    private var contextEnabled = true

    static func show(contextEnabled: Bool, error: Error? = nil) {
        let panel = current ?? ReviewSettings()
        current = panel
        panel.updateDependency(contextEnabled)
        if error != nil { panel.feedback.stringValue = "无法切换复核，请检查配置或重新保存。" }
        NSApp.activate(ignoringOtherApps: true)
        panel.window.makeKeyAndOrderFront(nil)
    }

    private override init() {
        super.init()
        window.title = "小秋拼音设置"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        buildForm()
        savedQwen = try? QwenPreferences.read()
        savedClef = try? ClefPreferences.read()
        qwen.state = savedQwen?.enabled == true ? .on : .off
        populate(savedClef ?? ClefPreferences())
        if savedQwen == nil || savedClef == nil {
            feedback.stringValue = "配置读取失败，保存将重建无效配置。"
        }
    }

    func windowWillClose(_ notification: Notification) {
        probe?.cancel()
        Self.current = nil
    }

    private final class Form: NSView { override var isFlipped: Bool { true } }

    private func buildForm() {
        let view = Form(frame: window.contentView!.bounds)
        window.contentView = view
        let left: CGFloat = 26, right = view.bounds.width - left
        func place(_ control: NSView, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) {
            control.frame = NSRect(x: x, y: y, width: width, height: height)
            view.addSubview(control)
        }
        func label(_ title: String, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, hint: Bool = false) {
            let field = NSTextField(labelWithString: title)
            field.font = .systemFont(ofSize: hint ? 12 : 13)
            field.textColor = hint ? .secondaryLabelColor : .labelColor
            place(field, x, y, width, 20)
        }
        func line(_ y: CGFloat) {
            let divider = NSBox()
            divider.boxType = .separator
            place(divider, left, y, right - left, 1)
        }
        func button(_ item: NSButton, _ action: Selector, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat) {
            item.target = self
            item.action = action
            item.bezelStyle = .rounded
            place(item, x, y, width, 32)
        }

        let writing = NSTextField(labelWithString: "个人写作模型")
        writing.font = .systemFont(ofSize: 16, weight: .semibold)
        place(writing, left, 16, 116, 24)
        label("用本机文稿学习你的用字习惯。", 150, 18, 232, hint: true)
        let manage = NSButton(title: "训练与管理…", target: nil, action: nil)
        button(manage, #selector(showWriting), right - 106, 10, 112)
        line(50)

        place(dependency, left, 65, right - left, 20)
        let qwenTitle = NSTextField(labelWithString: "启用 Qwen3-Reranker 重排")
        qwenTitle.font = .systemFont(ofSize: 16, weight: .semibold)
        place(qwenTitle, left, 96, 410, 22)
        qwen.setAccessibilityLabel(qwenTitle.stringValue)
        qwen.target = self
        qwen.action = #selector(refreshDependency)
        place(qwen, right - 40, 96, 40, 24)
        label("停顿后用本机 0.6B 模型复核疑难句。短时增加约 0.9 GB 内存，完成后释放。", left, 123, 500, hint: true)
        line(156)

        let title = NSTextField(labelWithString: "启用 Clef 2 复核")
        title.font = .systemFont(ofSize: 16, weight: .semibold)
        place(title, left, 176, 380, 22)
        enabled.setAccessibilityLabel(title.stringValue)
        enabled.target = self
        enabled.action = #selector(refreshDependency)
        place(enabled, right - 40, 176, 40, 24)
        label("复用本机服务，可单独开启。关闭后，小秋不会自动请求该服务。", left, 203, 500, hint: true)
        line(236)

        label("复核范围", left, 262, 106)
        scope.addItems(withTitles: ["仅疑难建议", "全部建议和自动纠错"])
        scope.setAccessibilityLabel("复核范围")
        place(scope, 144, 255, 382, 30)
        label("最低置信度", left, 304, 106)
        confidence.setAccessibilityLabel("最低置信度")
        confidence.target = self
        confidence.action = #selector(adjustConfidence)
        place(confidence, 146, 300, 306, 24)
        percentage.alignment = .right
        percentage.font = .monospacedDigitSystemFont(ofSize: 13, weight: .medium)
        place(percentage, right - 68, 304, 68, 20)
        line(344)

        label("本机服务", left, 369, 86)
        label("127.0.0.1", 146, 369, 76)
        label("端口", 232, 369, 38)
        port.delegate = self
        port.setAccessibilityLabel("本机端口，1024 到 65535")
        place(port, 272, 365, 94, 24)
        button(test, #selector(testConnection), right - 104, 360, 110)
        place(status, left, 402, right - left, 19)
        label("请求超时", left, 440, 106)
        timeout.setAccessibilityLabel("请求超时秒数，1 到 60")
        place(timeout, 146, 436, 62, 24)
        label("秒", 216, 440, 38)
        place(onlyLoaded, 268, 436, 258, 24)
        label("取消勾选后可按需加载模型，可能占用数十 GB 内存。冷启动建议设为 30 秒。", left, 475, 500, hint: true)
        label("小秋复用本机已安装的 Clef 2 服务，不会自动下载模型。", left, 501, 500, hint: true)
        label("开启复核后，会将待复核的输入内容发送到该本机服务。", left, 522, 500, hint: true)
        line(557)

        for field in [dependency, status, feedback] {
            field.font = .systemFont(ofSize: 12)
            field.textColor = .secondaryLabelColor
        }
        feedback.textColor = .systemRed
        let about = NSButton(title: "关于小秋…", target: nil, action: nil)
        button(about, #selector(showCredits), left - 6, 607, 88)
        feedback.maximumNumberOfLines = 2
        feedback.lineBreakMode = .byWordWrapping
        let lexicon = NSButton(title: "词库管理…", target: nil, action: nil)
        button(lexicon, #selector(showLexicon), left + 88, 607, 88)
        let fuzzy = NSButton(title: "模糊音…", target: nil, action: nil)
        button(fuzzy, #selector(showFuzzy), left + 182, 607, 76)
        let learning = NSButton(title: "智能选词学习…", target: nil, action: nil)
        button(learning, #selector(showLearning), left + 264, 607, 114)
        place(feedback, left, 566, right - left, 34)
        let cancel = NSButton(title: "取消", target: nil, action: nil)
        cancel.keyEquivalent = "\u{1b}"
        button(cancel, #selector(close), right - 108, 607, 54)
        let save = NSButton(title: "保存", target: nil, action: nil)
        save.keyEquivalent = "\r"
        button(save, #selector(saveSettings), right - 48, 607, 54)
    }

    @objc private func showWriting() { openWritingSettings() }

    @objc private func showLexicon() { openLexiconManager() }

    @objc private func showFuzzy() { FuzzySettings.show() }

    @objc private func showLearning() { LearningSettings.show() }

    func updateDependency(_ value: Bool) {
        contextEnabled = value
        refreshDependency()
    }

    @objc private func refreshDependency() {
        qwen.isEnabled = contextEnabled || qwen.state == .on
        enabled.isEnabled = contextEnabled || enabled.state == .on
        dependency.stringValue = contextEnabled
            ? "两个模型都可单独开启。全部关闭时，小秋仍会使用内置模型快速纠错。"
            : "「上下文纠错」已关闭。请先在输入法菜单中开启，复核才会生效。"
        dependency.textColor = contextEnabled ? .secondaryLabelColor : .labelColor
    }

    func updateSwitch(_ value: Bool) {
        savedClef?.enabled = value
        enabled.state = value ? .on : .off
        refreshDependency()
    }

    func updateQwen(_ value: Bool) {
        savedQwen = QwenPreferences(enabled: value)
        qwen.state = value ? .on : .off
        refreshDependency()
    }

    private func populate(_ value: ClefPreferences) {
        updateSwitch(value.enabled)
        scope.selectItem(at: value.scope == .ambiguous ? 0 : 1)
        confidence.doubleValue = value.confidence
        displayConfidence()
        port.stringValue = String(value.port)
        timeout.stringValue = String(value.timeout)
        onlyLoaded.state = value.onlyLoaded ? .on : .off
        clearTest()
    }

    @objc private func adjustConfidence() {
        confidence.doubleValue = (confidence.doubleValue * 100).rounded() / 100
        displayConfidence()
    }

    private func displayConfidence() {
        percentage.stringValue = confidence.doubleValue.formatted(.percent.precision(.fractionLength(0...2)))
    }

    func controlTextDidChange(_ obj: Notification) { clearTest() }

    private func clearTest() {
        probe?.cancel()
        probe = nil
        test.isEnabled = true
        status.textColor = .secondaryLabelColor
        status.stringValue = "测试只查询服务状态，不会加载模型或发送输入内容。"
    }

    private func number(_ field: NSTextField, range: ClosedRange<Int>, name: String) -> Int? {
        let text = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let value = Int(text), range.contains(value) else {
            feedback.stringValue = "请为\(name)输入 \(range.lowerBound) 至 \(range.upperBound) 的整数。"
            field.selectText(nil)
            return nil
        }
        return value
    }

    @objc private func testConnection() {
        feedback.stringValue = ""
        guard let port = number(port, range: ClefPreferences.ports, name: "端口") else { return }
        test.isEnabled = false
        status.textColor = .secondaryLabelColor
        status.stringValue = "正在查询本机 Clef 2 服务…"
        probe = Task { [weak self] in
            let result: String
            do {
                result = try await ClefHealthProbe().check(port: port)
            } catch URLError.cannotConnectToHost {
                result = "无法连接，请确认已在本地服务管理器中启动 Clef 2 并检查端口。"
            } catch URLError.timedOut {
                result = "连接超时，请稍后重试。"
            } catch {
                result = "未能验证 Clef 2 服务，请检查服务状态和端口。"
            }
            guard let self, !Task.isCancelled else { return }
            self.status.stringValue = result
            self.status.textColor = .labelColor
            self.test.isEnabled = true
        }
    }

    @objc private func showCredits() { XiaoqiuCredits.shared.show() }

    @objc private func close() { window.close() }

    @objc private func saveSettings() {
        guard let port = number(port, range: ClefPreferences.ports, name: "端口"),
              let timeout = number(timeout, range: ClefPreferences.timeouts, name: "超时秒数") else { return }
        let value = ClefPreferences(enabled: enabled.state == .on, port: port, timeout: timeout,
                                    confidence: confidence.doubleValue, onlyLoaded: onlyLoaded.state == .on,
                                    scope: scope.indexOfSelectedItem == 0 ? .ambiguous : .all)
        // Write only edited settings so one window cannot overwrite a menu
        // toggle for the other model while the form was open.
        let rerank = QwenPreferences(enabled: qwen.state == .on)
        if rerank != savedQwen {
            do {
                try rerank.write()
                savedQwen = rerank
            } catch {
                feedback.stringValue = "无法保存 qwen3.json，请检查文件权限。"
                return
            }
        }
        if value != savedClef {
            do {
                try value.write()
                savedClef = value
            } catch {
                feedback.stringValue = "无法保存 clef.json，请检查文件权限。"
                return
            }
        }
        close()
    }
}
