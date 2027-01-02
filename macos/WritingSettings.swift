import AppKit
import UniformTypeIdentifiers

private struct Report: Decodable {
    let documents, train_chars, valid_chars, duplicates, skipped, rows, epochs: Int
    let base_nll, personal_nll, base_top1, personal_top1: Double
    let eligible, wins, losses: Int
    let recommended, truncated: Bool
}

private struct Candidates: Decodable {
    let base, personal: [String]
}

private struct Failure: Decodable, Error {
    let error: String
}

// The helper owns all corpus processing. The UI only receives aggregate numbers
// and the candidates explicitly requested by the user.
private enum Trainer {
    static let directory = xiaoqiuDataDirectory.appendingPathComponent("Training", isDirectory: true)
    static var resources: URL? {
        let home = FileManager.default.homeDirectoryForCurrentUser
        let parent = Bundle.main.bundleURL.deletingLastPathComponent()
        var choices: [URL] = []
        // In the bundled settings app, always use the embedding IME's resources.
        if parent.lastPathComponent == "Helpers" {
            choices.append(parent.deletingLastPathComponent().appendingPathComponent("Resources"))
        }
        for root in [home.appendingPathComponent("Library/Input Methods"), parent] {
            choices.append(root.appendingPathComponent("小秋拼音输入法.app/Contents/Resources"))
        }
        let required = ["dict.bin", "model/gpt2_ane.mlmodelc/coremldata.bin", "model/gpt2_ane_aux.bin"]
        return choices.first { url in
            required.allSatisfy { FileManager.default.isReadableFile(atPath: url.appendingPathComponent($0).path) }
        }
    }

    static func newOutput() throws -> URL {
        let manager = FileManager.default
        let permissions: [FileAttributeKey: Any] = [.posixPermissions: 0o700]
        try manager.createDirectory(at: directory, withIntermediateDirectories: true, attributes: permissions)
        let attributes = try manager.attributesOfItem(atPath: directory.path)
        guard attributes[.type] as? FileAttributeType == .typeDirectory else {
            throw Failure(error: "训练目录不可用。")
        }
        try manager.setAttributes(permissions, ofItemAtPath: directory.path)
        return directory.appendingPathComponent(UUID().uuidString + ".xqhead")
    }

    static func run<T: Decodable>(_ process: Process, arguments: [String], input: Data?) -> Result<T, Failure> {
        let output = Pipe()
        let request = Pipe()
        process.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/personalize")
        process.arguments = arguments
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        if input != nil {
            process.standardInput = request
        } else {
            process.standardInput = FileHandle.nullDevice
        }
        do {
            try process.run()
        } catch {
            return .failure(Failure(error: "无法启动本机训练程序，请重新构建小秋写作训练。"))
        }
        if let input {
            _ = fcntl(request.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
            try? request.fileHandleForWriting.write(contentsOf: input)
            try? request.fileHandleForWriting.close()
        }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let decoder = JSONDecoder()
        if process.terminationStatus == 0, let value = try? decoder.decode(T.self, from: data) {
            return .success(value)
        }
        let error = try? decoder.decode(Failure.self, from: data)
        return .failure(error ?? Failure(error: "本机程序未返回有效结果，请检查输入法版本和可用内存后重试。"))
    }
}

private struct ModelList: Decodable {
    struct Model: Decodable {
        let file: String
        let modified, bytes: Int64
        let valid: Bool

        var url: URL { Trainer.directory.appendingPathComponent(file) }
        var title: String {
            let date = Date(timeIntervalSince1970: TimeInterval(modified))
            let name = url.deletingPathExtension().lastPathComponent
            let suffix = UUID(uuidString: name) == nil ? name : String(name.prefix(5))
            return date.formatted(.dateTime.year().month(.twoDigits).day(.twoDigits).hour().minute()) + " · " + suffix
        }
    }
    let active: String?
    let models: [Model]
}

@MainActor
final class WritingSettings: NSObject, NSWindowDelegate, NSTextFieldDelegate {
    private static var current: WritingSettings?
    static var busy: Bool { current?.process != nil || current?.saving == true }
    static func show() {
        let panel = current ?? WritingSettings()
        current = panel
        NSApp.activate(ignoringOtherApps: true)
        panel.window.makeKeyAndOrderFront(nil)
        panel.refresh()
    }

    private final class Form: NSView { override var isFlipped: Bool { true } }
    private let panel = Form(frame: NSRect(x: 0, y: 0, width: 684, height: 658))
    private let window = NSWindow(contentRect: .zero, styleMask: [.titled, .closable, .miniaturizable],
                                  backing: .buffered, defer: true)
    private var files: [URL] = []
    private var process: Process?
    private var training = false
    private var stopping = false
    private var saving = false
    private var sheet = false
    private var inventory = ModelList(active: nil, models: [])
    private var reports: [String: Report] = [:]
    // An external file can only be previewed. Destructive and activation
    // commands always use the filename returned by the helper's managed list.
    private var preview: URL?
    private var selected: ModelList.Model? {
        let i = models.indexOfSelectedItem
        return inventory.models.indices.contains(i) ? inventory.models[i] : nil
    }
    private var head: URL? { selected?.url ?? preview }

    private let live = NSTextField(labelWithString: "正在读取个人模型…")
    private let models = NSPopUpButton(frame: .zero, pullsDown: false)
    private let enable = NSButton(title: "启用所选", target: nil, action: nil)
    private let disable = NSButton(title: "关闭个人模型", target: nil, action: nil)
    private let remove = NSButton(title: "删除…", target: nil, action: nil)
    private let load = NSButton(title: "打开已有权重…", target: nil, action: nil)
    private let reveal = NSButton(title: "在访达中显示", target: nil, action: nil)
    private let save = NSButton(title: "保存副本…", target: nil, action: nil)
    private let count = NSTextField(labelWithString: "可多选 TXT、Markdown 或 DOCX 定稿")
    private let choose = NSButton(title: "选择文稿…", target: nil, action: nil)
    private let train = NSButton(title: "一键训练…", target: nil, action: nil)
    private let status = NSTextField(wrappingLabelWithString: "")
    private let spinner = NSProgressIndicator()
    private let summary = NSTextField(labelWithString: "")
    private let detail = NSTextField(labelWithString: "")
    private let hit = [NSTextField(labelWithString: "—"), NSTextField(labelWithString: "—")]
    private let nll = [NSTextField(labelWithString: "—"), NSTextField(labelWithString: "—")]
    private let verdict = NSTextField(labelWithString: "")
    private let context = NSTextField()
    private let pinyin = NSTextField()
    private let compare = NSButton(title: "对比候选", target: nil, action: nil)
    private let base = NSTextField(labelWithString: "—")
    private let personal = NSTextField(labelWithString: "—")
    private let missingResources = "未找到内置模型。请安装小秋拼音输入法，或把两个应用放在同一文件夹。"

    private override init() {
        super.init()
        window.title = "个人写作模型"
        window.isRestorable = false
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.setContentSize(panel.frame.size)
        window.contentView = panel
        layout()
        updateButtons()
        window.center()
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool { !Self.busy }
    func windowWillClose(_ notification: Notification) { Self.current = nil }
    func windowDidBecomeKey(_ notification: Notification) {
        if !sheet { refresh() }
    }

    private func layout() {
        func place(_ view: NSView, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat = 20) {
            view.frame = NSRect(x: x, y: y, width: w, height: h)
            panel.addSubview(view)
        }
        func title(_ text: String, _ y: CGFloat) {
            let label = NSTextField(labelWithString: text)
            label.font = .systemFont(ofSize: 16, weight: .semibold)
            place(label, 24, y, 170, 24)
        }
        func note(_ text: String, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
            let label = NSTextField(labelWithString: text)
            label.font = .systemFont(ofSize: 12)
            label.textColor = .secondaryLabelColor
            place(label, x, y, w)
        }
        func button(_ b: NSButton, _ action: Selector, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
            b.target = self
            b.action = action
            place(b, x, y, w, 32)
        }
        func rule(_ y: CGFloat) {
            let line = NSBox()
            line.boxType = .separator
            place(line, 24, y, 636, 1)
        }
        title("用文章训练", 17)
        note("只在本机处理，先移除敏感信息。训练完成后由你决定是否启用。", 248, 21, 414)
        button(choose, #selector(selectFiles), 18, 48, 114)
        count.font = .systemFont(ofSize: 12)
        count.textColor = .secondaryLabelColor
        place(count, 142, 56, 370)
        button(train, #selector(startOrStop), 532, 48, 134)
        train.bezelColor = .controlAccentColor
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        place(spinner, 25, 88, 16, 16)
        status.font = .systemFont(ofSize: 12)
        status.maximumNumberOfLines = 2
        place(status, 24, 87, 636, 34)
        rule(126)

        title("个人模型", 142)
        live.font = .systemFont(ofSize: 13, weight: .medium)
        live.alignment = .right
        live.lineBreakMode = .byTruncatingMiddle
        place(live, 166, 145, 494)
        models.target = self
        models.action = #selector(selectionChanged)
        models.setAccessibilityLabel("选择个人模型")
        place(models, 20, 173, 328, 29)
        button(enable, #selector(enableSelected), 353, 171, 98)
        button(disable, #selector(disableCurrent), 452, 171, 126)
        button(remove, #selector(confirmDeletion), 579, 171, 87)
        remove.hasDestructiveAction = true
        note("切换从下一次输入开始生效。", 24, 218, 235)
        button(load, #selector(openHead), 274, 209, 145)
        button(reveal, #selector(showInFinder), 422, 209, 127)
        button(save, #selector(saveCopy), 552, 209, 114)
        rule(251)

        title("验证结果", 267)
        summary.alignment = .right
        place(summary, 164, 270, 496)
        detail.font = .systemFont(ofSize: 12)
        detail.textColor = .secondaryLabelColor
        place(detail, 24, 295, 636)
        note("模型指标", 24, 325, 240)
        place(NSTextField(labelWithString: "同音字首选率（越高越好）"), 24, 348, 280)
        place(NSTextField(labelWithString: "平均负对数似然（越低越好）"), 24, 372, 280)
        for (i, name) in ["基础模型", "所选模型"].enumerated() {
            let x = CGFloat(343 + i * 162)
            note(name, x, 325, 135)
            hit[i].font = .monospacedDigitSystemFont(ofSize: 13, weight: .medium)
            nll[i].font = hit[i].font
            place(hit[i], x, 348, 135)
            place(nll[i], x, 372, 135)
        }
        verdict.font = .systemFont(ofSize: 12)
        place(verdict, 24, 405, 636)
        rule(435)

        title("试试同音字", 452)
        note("可在启用前对比。实际输入还会参考个人词库和选词记录。", 307, 456, 355)
        note("上文（取最近 20 个字）", 24, 486, 320)
        note("单字全拼（无声调）", 382, 486, 148)
        context.placeholderString = "输入已写好的上文"
        pinyin.placeholderString = "无声调全拼"
        context.setAccessibilityLabel("上文")
        pinyin.setAccessibilityLabel("单字全拼")
        for field in [context, pinyin] {
            field.delegate = self
            field.usesSingleLineMode = true
            field.controlSize = .large
        }
        place(context, 24, 508, 347, 29)
        place(pinyin, 382, 508, 140, 29)
        button(compare, #selector(probe), 532, 507, 134)
        for (i, field) in [base, personal].enumerated() {
            note(i == 0 ? "基础模型" : "所选模型", 24, CGFloat(556 + i * 29), 82)
            field.font = .systemFont(ofSize: 16, weight: .medium)
            place(field, 114, CGFloat(553 + i * 29), 541, 24)
        }
        note("个人模型包含学习到的用字偏好，保存副本时请选用私密的本机目录。", 24, 622, 635)
    }

    private func message(_ text: String, error: Bool = false) {
        status.stringValue = text
        status.textColor = error ? .systemRed : .secondaryLabelColor
        status.toolTip = text
    }

    private func updateButtons() {
        let busy = process != nil || saving
        choose.isEnabled = !busy
        load.isEnabled = !busy
        train.title = training ? (stopping ? "正在停止…" : "停止训练") : (files.isEmpty ? "一键训练…" : "开始训练")
        train.isEnabled = training ? !stopping : !busy
        models.isEnabled = !busy && (!inventory.models.isEmpty || preview != nil)
        let usable = selected?.valid ?? (preview != nil)
        enable.isEnabled = !busy && selected?.valid == true && selected?.file != inventory.active
        disable.isEnabled = !busy && inventory.active != nil
        remove.isEnabled = !busy && selected != nil
        save.isEnabled = !busy && selected?.valid == true
        reveal.isEnabled = !busy && head != nil
        for field in [compare, context, pinyin] as [NSControl] {
            field.isEnabled = !busy && usable
        }
        compare.keyEquivalent = compare.isEnabled ? "\r" : ""
        window.standardWindowButton(.closeButton)?.isEnabled = !busy
        status.frame.origin.x = busy ? 48 : 24
        status.frame.size.width = busy ? 612 : 636
        if busy { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
    }

    private func execute<T: Decodable>(_ arguments: [String], input: Data? = nil,
                                       done: @escaping (T) -> Void) {
        guard process == nil, !saving else { return }
        let job = Process()
        process = job
        training = arguments.first == "train"
        stopping = false
        updateButtons()
        DispatchQueue.global(qos: .userInitiated).async {
            let result: Result<T, Failure> = Trainer.run(job, arguments: arguments, input: input)
            DispatchQueue.main.async {
                self.process = nil
                self.training = false
                if self.stopping {
                    self.message("已停止训练，当前输入模型不变。")
                    self.refresh()
                } else {
                    switch result {
                    case .success(let value): done(value)
                    case .failure(let failure):
                        self.message(failure.error, error: true)
                        if arguments.first != "list" { self.refresh() }
                    }
                }
                self.updateButtons()
            }
        }
    }

    private func render(_ state: ModelList, select file: String? = nil, external: Bool = false) {
        let old = head
        let keepPreview = external || (file == nil && preview != nil && old == preview)
        let preferred = file ?? selected?.file
        inventory = state
        let active = state.models.first { $0.file == state.active }
        if let active, active.valid {
            live.stringValue = "正在使用　" + active.title
            live.textColor = .systemGreen
        } else if state.active != nil {
            live.stringValue = "个人模型不可用，已回退到基础模型"
            live.textColor = .systemOrange
        } else {
            live.stringValue = "当前使用基础模型"
            live.textColor = .secondaryLabelColor
        }
        models.removeAllItems()
        for model in state.models {
            let suffix = !model.valid ? "（不可用）" : model.file == state.active ? "（已启用）" : ""
            // Adding menu items directly also supports repeated display names.
            let item = NSMenuItem(title: model.title + suffix, action: nil, keyEquivalent: "")
            item.toolTip = model.file + " · " + ByteCountFormatter.string(fromByteCount: model.bytes, countStyle: .file)
            models.menu?.addItem(item)
        }
        if let preview { models.addItem(withTitle: "仅预览 · " + preview.lastPathComponent) }
        if keepPreview {
            models.selectItem(at: state.models.count)
        } else if let i = state.models.firstIndex(where: { $0.file == preferred })
            ?? state.models.firstIndex(where: { $0.file == state.active }) {
            models.selectItem(at: i)
        } else if models.numberOfItems == 0 {
            models.addItem(withTitle: "尚无个人模型")
        } else {
            models.selectItem(at: 0)
        }
        if old != head { clearCandidates() }
        displayReport()
        updateButtons()
    }

    private func refresh(select file: String? = nil, notice: String? = nil) {
        guard process == nil, !saving else { return }
        execute(["list", "--dir", Trainer.directory.path]) { (state: ModelList) in
            self.render(state, select: file)
            if let file, self.selected?.file != file || self.selected?.valid != true {
                self.message("新模型无法读取，请检查本机训练目录。", error: true)
            } else if let notice {
                self.message(notice)
            } else if self.status.stringValue.isEmpty {
                if Trainer.resources == nil { self.message(self.missingResources, error: true) }
                else { self.message("点「一键训练…」选定文稿后立即开始。本机会留出部分内容做独立验证。") }
            }
        }
    }

    @objc private func selectionChanged() {
        clearCandidates()
        displayReport()
        updateButtons()
        if selected?.valid == false { message("此模型已损坏或版本不兼容，可删除后重新训练。", error: true) }
        else if selected == nil { message("外部文件仅用于对比，不会更改输入法。") }
        else { message("选择模型只会更新预览。点「启用所选」才会切换输入模型。") }
    }

    private func displayReport() {
        guard let model = selected, model.valid, let report = reports[model.file] else {
            for field in hit + nll { field.stringValue = "—" }
            summary.stringValue = head == nil ? "训练完成后显示本次验证结果" : "所选模型暂无本次验证结果"
            detail.stringValue = "训练时会自动留出约两成文稿，用于比较两个模型的预测效果。"
            verdict.stringValue = head == nil ? "请先训练个人模型。" :
                (selected?.valid == false ? "模型不可用，仍可删除此文件。" : "可以在下方输入一段上文和拼音，查看两组候选。")
            verdict.textColor = .secondaryLabelColor
            return
        }
        summary.stringValue = "文稿 \(report.documents) 份　训练 \(report.train_chars.formatted()) 字　独立验证 \(report.valid_chars.formatted()) 字"
        detail.stringValue = "去重 \(report.duplicates) 段　　跳过 \(report.skipped) 段　　学习 \(report.rows) 个字　　训练 \(report.epochs) 轮"
        hit[0].stringValue = report.eligible == 0 ? "暂无数据" : String(format: "%.2f%%", report.base_top1 * 100)
        hit[1].stringValue = report.eligible == 0 ? "暂无数据" : String(format: "%.2f%%", report.personal_top1 * 100)
        nll[0].stringValue = String(format: "%.4f", report.base_nll)
        nll[1].stringValue = String(format: "%.4f", report.personal_nll)
        let result = report.recommended ? "值得试用" : "建议保留基础模型"
        verdict.stringValue = "评测 \(report.eligible) 个同音字，首选由错变对 \(report.wins) 次、由对变错 \(report.losses) 次。\(result)。"
        verdict.textColor = .labelColor
    }

    private func change(_ action: String, model: ModelList.Model? = nil,
                        resources: URL? = nil, notice: String) {
        var args = [action, "--dir", Trainer.directory.path]
        if let model { args += ["--file", model.file] }
        if let resources { args += ["--resources", resources.path] }
        message("正在更新个人模型…")
        execute(args) { (state: ModelList) in
            if action == "delete", let model { self.reports.removeValue(forKey: model.file) }
            self.render(state)
            self.message(notice)
        }
    }

    @objc private func enableSelected() {
        guard let model = selected, model.valid else { return }
        guard let resources = Trainer.resources else { message(missingResources, error: true); return }
        change("enable", model: model, resources: resources, notice: "已启用所选模型，下次输入时生效。原有个人词库和选词记录不变。")
    }

    @objc private func disableCurrent() {
        change("disable", notice: "已关闭个人模型，下次输入将使用基础模型。个人模型已保留，随时可以重新启用。")
    }

    @objc private func confirmDeletion() {
        guard let model = selected, process == nil else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "删除个人模型「\(model.title)」？"
        let current = inventory.active == model.file
        let effect = current ? "这份模型正在使用，删除后将切回基础模型。" : "如果此模型已启用，删除后将切回基础模型。"
        alert.informativeText = effect + "删除无法撤销。原始文稿、其他模型、个人词库和选词记录都会保留。"
        alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
        alert.addButton(withTitle: "删除").hasDestructiveAction = true
        sheet = true
        defer { sheet = false }
        guard alert.runModal() == .alertSecondButtonReturn else { return }
        change("delete", model: model, notice: "已删除所选个人模型。")
    }

    @objc private func selectFiles() { _ = pick(start: false) }
    private func pick(start: Bool) -> Bool {
        let picker = NSOpenPanel()
        let formats = ["txt", "md", "markdown", "docx"]
        picker.allowedContentTypes = formats.compactMap { UTType(filenameExtension: $0) }
        picker.canChooseDirectories = false
        picker.allowsMultipleSelection = true
        picker.prompt = start ? "开始训练" : "选择"
        picker.message = "选 1 至 128 份自己的定稿，建议共 5 千到 2 万字。清洗后最多用 24,000 个字符。"
        sheet = true
        defer { sheet = false }
        guard picker.runModal() == .OK else { return false }
        guard (1...128).contains(picker.urls.count),
              picker.urls.allSatisfy({ formats.contains($0.pathExtension.lowercased()) }) else {
            message("请重新选择 1 至 128 个 TXT、MD、Markdown 或 DOCX 文件。", error: true)
            return false
        }
        files = picker.urls
        count.stringValue = "已选择 \(files.count) 份文稿"
        updateButtons()
        message("清洗去重后，至少需要 256 个训练汉字和 64 个独立验证汉字。")
        return true
    }

    @objc private func startOrStop() {
        if let process {
            if training && process.isRunning {
                stopping = true
                process.terminate()
                updateButtons()
            }
            return
        }
        guard let resources = Trainer.resources else { message(missingResources, error: true); return }
        guard !files.isEmpty || pick(start: true) else { return }
        guard let output = try? Trainer.newOutput() else {
            message("无法创建私密训练目录，请检查应用支持文件夹的权限。", error: true)
            return
        }
        message("正在本机清洗文稿、训练和验证。训练期间可继续使用当前输入法。")
        execute(["train", "--resources", resources.path, "--out", output.path, "--"] + files.map(\.path)) {
            (report: Report) in
            self.files = []
            self.count.stringValue = "可多选 TXT、Markdown 或 DOCX 定稿"
            self.reports[output.lastPathComponent] = report
            let note = report.truncated ? "文稿超过 24,000 字符，已使用其中一部分。" : ""
            self.refresh(select: output.lastPathComponent,
                         notice: note + "训练完成。新模型尚未启用，点「启用所选」即可用于打字。")
        }
    }

    private func clearCandidates() {
        base.stringValue = "—"
        personal.stringValue = "—"
    }
    func controlTextDidChange(_ notification: Notification) { clearCandidates() }

    @objc private func probe() {
        guard let head, process == nil else { return }
        guard let resources = Trainer.resources else { message(missingResources, error: true); return }
        let text = context.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let syllable = pinyin.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased().replacingOccurrences(of: "ü", with: "v")
        guard text.count <= 128, text.utf8.count <= 1024 else {
            message("请截取较短的上文，最多 128 个字。", error: true)
            return
        }
        guard (1...7).contains(syllable.utf8.count), syllable.utf8.allSatisfy({ (97...122).contains($0) }),
              let data = try? JSONEncoder().encode(["context": String(text.suffix(20)), "pinyin": syllable]) else {
            message("请输入一个不带声调的全拼音节，例如 yin。", error: true)
            return
        }
        message("正在用同一段上文对比两组候选…")
        execute(["probe", "--resources", resources.path, "--head", head.path], input: data) {
            (candidates: Candidates) in
            self.base.stringValue = candidates.base.isEmpty ? "暂无候选" : candidates.base.prefix(5).joined(separator: "　　 ")
            self.personal.stringValue = candidates.personal.isEmpty ? "暂无候选" : candidates.personal.prefix(5).joined(separator: "　　 ")
            self.message("已对比前五个同音候选。可以更换上文或拼音再试。")
        }
    }

    @objc private func showInFinder() {
        if let head { NSWorkspace.shared.activateFileViewerSelecting([head]) }
    }

    @objc private func openHead() {
        let picker = NSOpenPanel()
        picker.directoryURL = Trainer.directory
        picker.allowedContentTypes = [UTType(filenameExtension: "xqhead") ?? .data]
        picker.canChooseDirectories = false
        picker.prompt = "用于对比"
        picker.message = "可打开现有的 .xqhead 文件。外部文件只用于预览。"
        sheet = true
        defer { sheet = false }
        guard picker.runModal() == .OK, let url = picker.url else { return }
        if let model = inventory.models.first(where: { $0.url.standardizedFileURL == url.standardizedFileURL }) {
            render(inventory, select: model.file)
        } else {
            preview = url
            render(inventory, external: true)
        }
        selectionChanged()
    }

    @objc private func saveCopy() {
        guard let model = selected, model.valid else { return }
        let picker = NSSavePanel()
        picker.allowedContentTypes = [UTType(filenameExtension: "xqhead") ?? .data]
        picker.nameFieldStringValue = "小秋个人模型.xqhead"
        picker.message = "权重可能反映你的写作习惯，建议保存在私密的本机目录。"
        sheet = true
        defer { sheet = false }
        guard picker.runModal() == .OK, let url = picker.url else { return }
        saving = true
        updateButtons()
        DispatchQueue.global(qos: .userInitiated).async {
            let copied: Bool
            do {
                try FileManager.default.copyItem(at: model.url, to: url)
                copied = true
            } catch { copied = false }
            DispatchQueue.main.async {
                self.saving = false
                self.updateButtons()
                self.message(copied ? "个人模型副本已保存。" : "未能保存副本，请使用新的文件名或更换目录。", error: !copied)
            }
        }
    }
}
