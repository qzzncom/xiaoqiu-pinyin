import AppKit
import InputMethodKit

private struct ModelUpdate: Decodable {
    let handled: Bool
    let commit: String
    let learningToken: UInt64?
    let raw: String
    let preedit: String
    let caret: Int
    let items: [String]
    let page: Int
    let prev: Bool
    let next: Bool
    let ascii: Bool
    let highlight: Int?
    let expanded: Bool
    let choosingColumn: Bool
}

@objc(XiaoqiuInputController)
final class XiaoqiuInputController: IMKInputController {
    private static let replacement = NSRange(location: NSNotFound, length: 0)
    private static let authenticationClients: Set<String> = [
        "com.apple.loginwindow", "com.apple.SecurityAgent", "com.apple.LocalAuthentication.UIAgent"
    ]
    private let decoder = JSONDecoder()
    private var session: UnsafeMutableRawPointer?
    private var review: DocumentReview?
    private var learningEnabled = true
    private lazy var learning = SelectionLearning(settle: { [weak self] token in
        guard let self, let session = self.session, self.syncLearning() else { return }
        xq_finish_learning(session, token)
    }) { [weak self] token, start, count in
        guard let self, let session = self.session, self.syncLearning() else { return }
        _ = xq_learn_retained(session, token, UInt32(start), UInt32(count))
    }
    private weak var input: IMKTextInput?
    private var panel: CandidateBar?
    private var lastUpdate: ModelUpdate?
    private var polling: Timer?
    private var messageTimer: Timer?
    private var shiftTime: TimeInterval?
    private var isEditingClient = false
    private var currentApp: String?
    private var isEnglish = false

    override init!(server: IMKServer!, delegate: Any!, client: Any!) {
        input = client as? IMKTextInput
        super.init(server: server, delegate: delegate, client: client)
        session = xq_session()
        if let session {review=DocumentReview(session)}
    }

    deinit {
        polling?.invalidate()
        messageTimer?.invalidate()
        review=nil
        if let session { xq_destroy(session) }
    }

    @discardableResult
    private func syncLearning() -> Bool {
        let enabled = LearningPreferences.enabled
        if enabled != learningEnabled {
            learningEnabled = enabled
            learning.reset()
            if let session { xq_set_learning(session, enabled ? 1 : 0) }
        }
        return enabled
    }

    override func activateServer(_ sender: Any!) {
        learning.reset()
        syncLearning()
        input = sender as? IMKTextInput ?? input
        shiftTime = nil
        currentApp = input?.bundleIdentifier()
        if !Self.authenticationClients.contains(currentApp ?? "") {
            input?.overrideKeyboard(withKeyboardNamed: "com.apple.keylayout.ABC")
        }
    }

    override func deactivateServer(_ sender: Any!) {
        finish(true)
        input = nil
        currentApp = nil
    }

    override func inputControllerWillClose() {
        finish(false)
        panel = nil
        input = nil
        super.inputControllerWillClose()
    }

    override func hidePalettes() {
        stopPresenting()
        super.hidePalettes()
    }

    override func commitComposition(_ sender: Any!) {
        if input == nil { input = sender as? IMKTextInput }
        finish(true)
    }

    override func recognizedEvents(_ sender: Any!) -> Int {
        Int(NSEvent.EventTypeMask([.keyDown, .flagsChanged]).rawValue)
    }

    override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
        guard let event, let session, !isEditingClient, review?.inserting != true,
              let client = sender as? IMKTextInput ?? input else { return false }
        let app = client.bundleIdentifier() ?? ""
        if Self.authenticationClients.contains(app) {
            learning.reset()
            review?.reset()
            _ = xq_reset(session, 0)
            lastUpdate = nil
            shiftTime = nil
            stopPresenting()
            return false
        }
        if let previous = currentApp, previous != app {
            learning.reset()
            review?.reset()
            _ = xq_reset(session, 0)
            lastUpdate = nil
            shiftTime = nil
            stopPresenting()
        }
        input = client
        currentApp = app
        let mods = event.modifierFlags
        if event.type == .flagsChanged {
            guard event.keyCode == 56 || event.keyCode == 60 else { shiftTime = nil; return false }
            if mods.contains(.shift) {
                shiftTime = mods.intersection([.command, .control, .option, .capsLock]).isEmpty ? event.timestamp : nil
            } else {
                defer { shiftTime = nil }
                if let time = shiftTime, (0...0.5).contains(event.timestamp - time) { toggleLanguage() }
            }
            return false
        }
        shiftTime = nil
        guard event.type == .keyDown else { return false }
        let learns = syncLearning()
        if review?.key(event,client:client,composing:lastUpdate != nil)==true {
            learning.reset()
            return true
        }
        if learns && lastUpdate == nil && !isEnglish {
            learning.key(event, client: client)
        }
        var flags: UInt32 = 0
        if mods.contains(.shift) { flags |= 1 }
        if mods.contains(.control) { flags |= 2 }
        if mods.contains(.option) { flags |= 4 }
        if mods.contains(.command) { flags |= 8 }
        if mods.contains(.capsLock) { flags |= 16 }
        let text = event.characters ?? ""
        // Snapshot these preferences once per composition. Changing a switch
        // must never move a highlighted candidate or reset a partial phrase.
        if lastUpdate == nil, !isEnglish, flags == 0, let first = text.utf8.first, (97...122).contains(first) {
            xq_set_fuzzy(session, FuzzyPreferences.mask)
        }
        return consume(xq_key(session, Int32(event.keyCode), text, flags))
    }

    private func finish(_ commit: Bool) {
        guard let session, !isEditingClient, review?.inserting != true else { return }
        learning.reset()
        syncLearning()
        review?.reset()
        shiftTime = nil
        consume(xq_reset(session, commit ? 1 : 0))
        lastUpdate = nil
        stopPresenting()
    }

    private func stopPresenting() {
        polling?.invalidate()
        polling = nil
        messageTimer?.invalidate()
        messageTimer = nil
        panel?.orderOut(nil)
    }

    private func candidateBar() -> CandidateBar {
        if let panel { return panel }
        let result = CandidateBar()
        result.choose = { [weak self] index in
            guard let self, let session = self.session, self.lastUpdate?.items.indices.contains(index) == true else { return }
            self.syncLearning()
            self.consume(xq_select(session, Int32(index)))
        }
        result.page = { [weak self] forward in
            guard let self, let session = self.session else { return }
            self.consume(xq_key(session, forward ? 121 : 116, "", 0))
        }
        panel = result
        return result
    }

    private func insertionRect(_ target: IMKTextInput) -> NSRect {
        var rect = NSRect.zero
        _ = target.attributes(forCharacterIndex: 0, lineHeightRectangle: &rect)
        return rect
    }

    private func startPolling() {
        guard polling == nil else { return }
        let timer = Timer(timeInterval: 0.020, repeats: true) { [weak self] timer in
            guard let self, let session = self.session, self.input != nil else {
                timer.invalidate()
                return
            }
            if !self.isEditingClient { self.consume(xq_poll(session)) }
        }
        timer.tolerance = 0.003
        polling = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    @discardableResult
    private func consume(_ json: UnsafePointer<CChar>?) -> Bool {
        guard let json, let update = try? decoder.decode(ModelUpdate.self, from: Data(bytes: json, count: strlen(json))) else {
            return false
        }
        isEnglish = update.ascii
        let previous = lastUpdate
        lastUpdate = update.raw.isEmpty ? nil : update
        guard let input else { return update.handled }
        isEditingClient = true
        defer { isEditingClient = false }
        let replacement = Self.replacement
        if !update.commit.isEmpty {
            let token = learningEnabled ? update.learningToken : nil
            let mark = token == nil ? nil : input.markedRange()
            input.insertText(update.commit, replacementRange: replacement)
            if let token {
                learning.committed(update.commit, token: token, client: input, markedRange: mark)
            } else {
                learning.reset()
            }
            review?.committed(update.commit,composing:!update.raw.isEmpty)
        }
        guard !update.raw.isEmpty else {
            if previous != nil && update.commit.isEmpty {
                input.setMarkedText("", selectionRange: NSRange(location: 0, length: 0), replacementRange: replacement)
            }
            if previous != nil || messageTimer != nil { stopPresenting() }
            return update.handled
        }

        messageTimer?.invalidate()
        messageTimer = nil
        if previous?.preedit != update.preedit || previous?.caret != update.caret || !update.commit.isEmpty {
            let caret = min(max(0, update.caret), update.preedit.utf16.count)
            let marked = NSAttributedString(string: update.preedit, attributes: [
                .underlineStyle: NSUnderlineStyle.single.rawValue
            ])
            input.setMarkedText(marked, selectionRange: NSRange(location: caret, length: 0), replacementRange: replacement)
        }
        if update.items.isEmpty {
            panel?.orderOut(nil)
        } else {
            candidateBar().present(update.items, selection: update.highlight ?? 0, prev: update.prev, next: update.next,
                                   anchor: insertionRect(input), expanded: update.expanded,
                                   choosingColumn: update.choosingColumn)
        }
        startPolling()
        return update.handled
    }

    private func toggleLanguage() {
        guard let session else { return }
        learning.reset()
        syncLearning()
        review?.reset()
        consume(xq_key(session, 1000, "", 0))
        guard let input, lastUpdate == nil else { return }
        candidateBar().present([isEnglish ? "英" : "中"], selection: -1, prev: false, next: false,
                               anchor: insertionRect(input), message: true)
        messageTimer = Timer.scheduledTimer(withTimeInterval: 0.65, repeats: false) { [weak self] _ in
            self?.panel?.orderOut(nil)
            self?.messageTimer = nil
        }
    }

    override func menu() -> NSMenu! {
        let menu = NSMenu()
        menu.autoenablesItems = false
        let mode = menu.addItem(withTitle: isEnglish ? "切换到中文全拼" : "切换到英文", action: #selector(changeLanguage(_:)), keyEquivalent: "")
        mode.target = self
        menu.addItem(withTitle: "模糊音…", action: #selector(showFuzzy(_:)), keyEquivalent: "").target = self
        let learn = menu.addItem(withTitle: "智能选词学习", action: #selector(toggleLearning(_:)), keyEquivalent: "")
        learn.target = self
        learn.state = syncLearning() ? .on : .off
        learn.toolTip = "学习主动选词和删字后保留的字词。关闭后暂停记录和排序加权。"
        menu.addItem(withTitle: "学习记录…", action: #selector(showLearning(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: "个人写作模型…", action: #selector(showWriting(_:)), keyEquivalent: "").target = self
        menu.addItem(.separator())
        let correction=menu.addItem(withTitle:"上下文纠错",action:#selector(toggleReview(_:)),keyEquivalent:"")
        correction.target=self
        correction.state=review?.syncEnabled()==true ? .on:.off
        let qwen = menu.addItem(withTitle: "启用 Qwen3-Reranker 重排", action: #selector(toggleQwen(_:)), keyEquivalent: "")
        qwen.target = self
        qwen.state = (try? QwenPreferences.read().enabled) == true ? .on : .off
        qwen.isEnabled = correction.state == .on || qwen.state == .on
        qwen.toolTip = "需开启「上下文纠错」。停顿后按需加载本机 Qwen3，复核结束后退出。"
        let clef = menu.addItem(withTitle: "启用 Clef 2 复核", action: #selector(toggleClef(_:)), keyEquivalent: "")
        clef.target = self
        clef.state = (try? ClefPreferences.read().enabled) == true ? .on : .off
        clef.isEnabled = correction.state == .on || clef.state == .on
        clef.toolTip = "需开启「上下文纠错」。复核时只连接本机的 Clef 2 服务。"
        menu.addItem(withTitle: "输入法设置…", action: #selector(showReviewSettings(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: "词库管理…", action: #selector(showLexicon(_:)), keyEquivalent: "").target = self
        menu.addItem(.separator())
        if let status = xq_status() {
            menu.addItem(withTitle: String(cString: status), action: nil, keyEquivalent: "").isEnabled = false
        }
        menu.addItem(withTitle: "打开用户数据文件夹", action: #selector(showFolder(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: "使用说明", action: #selector(showHelp(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: "关于小秋拼音输入法…", action: #selector(showCredits(_:)), keyEquivalent: "").target = self
        return menu
    }

    @objc private func showCredits(_ sender: Any?) {
        DispatchQueue.main.async { XiaoqiuCredits.shared.show() }
    }

    @objc private func showFuzzy(_ sender: Any?) {
        DispatchQueue.main.async { FuzzySettings.show() }
    }

    @objc private func toggleLearning(_ sender: Any?) {
        LearningPreferences.enabled.toggle()
        syncLearning()
    }

    @objc private func showLearning(_ sender: Any?) {
        DispatchQueue.main.async { LearningSettings.show() }
    }

    @objc private func toggleReview(_ sender:Any?) {
        guard let review else { return }
        review.setEnabled(!review.syncEnabled())
        let enabled = review.enabled
        DispatchQueue.main.async { ReviewSettings.current?.updateDependency(enabled) }
    }

    @objc private func toggleQwen(_ sender: Any?) {
        let contextEnabled = review?.syncEnabled() == true
        do {
            var preferences = try QwenPreferences.read()
            guard contextEnabled || preferences.enabled else { return }
            preferences.enabled.toggle()
            try preferences.write()
            review?.reset()
            let enabled = preferences.enabled
            DispatchQueue.main.async { ReviewSettings.current?.updateQwen(enabled) }
        } catch {
            DispatchQueue.main.async { ReviewSettings.show(contextEnabled: contextEnabled, error: error) }
        }
    }

    @objc private func toggleClef(_ sender: Any?) {
        let contextEnabled = review?.syncEnabled() == true
        do {
            var preferences = try ClefPreferences.read()
            guard contextEnabled || preferences.enabled else { return }
            preferences.enabled.toggle()
            try preferences.write()
            review?.reset()
            let enabled = preferences.enabled
            DispatchQueue.main.async { ReviewSettings.current?.updateSwitch(enabled) }
        } catch {
            DispatchQueue.main.async { ReviewSettings.show(contextEnabled: contextEnabled, error: error) }
        }
    }

    @objc private func showReviewSettings(_ sender: Any?) {
        let contextEnabled = review?.syncEnabled() == true
        DispatchQueue.main.async { ReviewSettings.show(contextEnabled: contextEnabled) }
    }

    @MainActor @objc private func showWriting(_ sender: Any?) { openWritingSettings() }
    @MainActor @objc private func showLexicon(_ sender: Any?) { openLexiconManager() }
    @objc private func changeLanguage(_ sender: Any?) { toggleLanguage() }

    @objc private func showFolder(_ sender: Any?) {
        NSWorkspace.shared.open(xiaoqiuDataDirectory)
    }

    @objc private func showHelp(_ sender: Any?) {
        DispatchQueue.main.async {
            let alert = NSAlert()
            alert.messageText = "小秋拼音输入法"
            alert.informativeText = """
            全拼用 nihao 输入「你好」，用单引号隔开音节，如 xi'an。
            输入「我今天不想去上学」时，可用简拼 wjtbxqsx，也可混合输入 wjtbxiangqushangxue。
            在菜单的「模糊音…」中可分别开启每对平翘舌和前后鼻音，从下一串拼音开始生效。

            数字 1 至 5 直接选词，Tab 移到下一项，− 和 = 翻页。
            有多行候选时按 ↓ 展开，先按数字选行，再按数字选词。比如 ↓ 5 3 选择第 5 行第 3 个。按空格确认高亮项，也可直接点击。
            展开时 ↑ ↓ 换行，← → 选词，Esc 收起。收起后 ← → 移动拼音光标，Esc 取消输入。回车输入原文，轻按 Shift 切换中英文。

            在「个人写作模型…」中点「一键训练…」，选自己的定稿。训练后可对比候选、启用、关闭或删除模型。

            「智能选词学习」默认开启。例如打出「桦树」再删掉「树」，可提高「桦」在 hua 下的排序。在「学习记录…」中可查看、清除记录。

            「上下文纠错」只复核本次连续输入。自动纠正后可按 Esc 撤销，带下划线的建议可按 Tab 采用。可在菜单关闭。

            Qwen3-Reranker 和 Clef 2 默认关闭，可在「输入法设置…」中单独启用。关闭两者仍保留快速纠错。模型来源与许可可在「关于小秋拼音输入法…」查看。

            在「词库管理…」中导入搜狗个人词库或细胞词库，编辑和导出个人词库，或单独启停专业词库。更改从下一次输入开始生效。
            候选计算与选词记录都保留在本机。
            """
            alert.addButton(withTitle: "知道了")
            NSApp.activate(ignoringOtherApps: true)
            alert.runModal()
        }
    }
}
