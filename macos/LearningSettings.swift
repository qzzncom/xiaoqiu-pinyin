import AppKit

enum LearningPreferences {
    private static let key = "disableSmartLearning"
    static var enabled: Bool {
        get { !InputDefaults.shared.bool(forKey: key) }
        set { InputDefaults.shared.set(!newValue, forKey: key) }
    }
}

// selected.tsv also contains older two-column selections and optional fuzzy masks.
private struct LearningRow {
    let pinyin, word: String
    let count: UInt16?

    static func load(in directory: URL) throws -> [LearningRow] {
        let text: String
        do {
            text = try String(contentsOf: directory.appendingPathComponent("selected.tsv"), encoding: .utf8)
        } catch CocoaError.fileReadNoSuchFile {
            return []
        }
        var records: [LearningRow] = []
        for line in text.split(whereSeparator: \.isNewline) where !line.hasPrefix("#") {
            let fields = line.split(separator: "\t", omittingEmptySubsequences: false)
            guard fields.count >= 2, !fields[0].isEmpty, !fields[1].isEmpty else { continue }
            let count = fields.dropFirst(2).first { $0.hasPrefix("learn=") }
                .flatMap { UInt16($0.dropFirst("learn=".count)) }
            records.append(Self(pinyin: String(fields[0]), word: String(fields[1]), count: count))
        }
        return records.sorted {
            if $0.count != $1.count { return ($0.count ?? 0) > ($1.count ?? 0) }
            if $0.pinyin != $1.pinyin { return $0.pinyin < $1.pinyin }
            return $0.word < $1.word
        }
    }
}

@MainActor
final class LearningSettings: NSObject, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate {
    private static var current: LearningSettings?
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 590, height: 506),
                                  styleMask: [.titled, .closable], backing: .buffered, defer: true)
    private let toggle = NSSwitch()
    private let table = NSTableView()
    private let scope = NSSegmentedControl(labels: ["全部", "以词定字", "主动选词"],
                                            trackingMode: .selectOne, target: nil, action: nil)
    private let summary = NSTextField(labelWithString: "")
    private let empty = NSTextField(labelWithString: "")
    private let clear = NSButton(title: "清除全部学习记录…", target: nil, action: nil)
    private var records: [LearningRow] = []
    private var rows: [LearningRow] = []
    private var loading: Task<Void, Never>?
    private var clearing = false

    static func show() {
        let panel = current ?? LearningSettings()
        current = panel
        panel.refresh()
        NSApp.activate(ignoringOtherApps: true)
        panel.window.makeKeyAndOrderFront(nil)
    }

    private override init() {
        super.init()
        window.title = "智能选词学习"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        buildForm()
    }

    func windowDidBecomeKey(_ notification: Notification) {
        if loading == nil { refresh() }
    }
    func windowShouldClose(_ sender: NSWindow) -> Bool { !clearing }
    func windowWillClose(_ notification: Notification) {
        loading?.cancel()
        Self.current = nil
    }

    private final class Form: NSView { override var isFlipped: Bool { true } }

    private func buildForm() {
        let view = Form(frame: window.contentView!.bounds)
        window.contentView = view
        let left: CGFloat = 24, width = view.bounds.width - 2 * left
        func place(_ control: NSView, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
            control.frame = NSRect(x: x, y: y, width: w, height: h)
            view.addSubview(control)
        }
        func hint(_ text: String, _ y: CGFloat) {
            let field = NSTextField(labelWithString: text)
            field.font = .systemFont(ofSize: 12)
            field.textColor = .secondaryLabelColor
            place(field, left, y, width, 20)
        }
        let title = NSTextField(labelWithString: "智能选词学习")
        title.font = .systemFont(ofSize: 16, weight: .semibold)
        place(title, left, 19, 420, 24)
        toggle.setAccessibilityLabel(title.stringValue)
        toggle.target = self
        toggle.action = #selector(setEnabled)
        place(toggle, 522, 16, 44, 26)
        hint("小秋会记住你的选词。比如打出「桦树」后删掉「树」，下次输入 hua 时「桦」会更靠前。", 49)
        hint("关闭后，小秋会保留已有记录，暂停学习和按记录排序。个人词库仍然有效。", 70)
        let line = NSBox()
        line.boxType = .separator
        place(line, left, 101, width, 1)
        summary.font = .systemFont(ofSize: 14, weight: .semibold)
        place(summary, left, 122, 234, 22)
        scope.selectedSegment = 0
        scope.setAccessibilityLabel("按学习来源筛选")
        scope.target = self
        scope.action = #selector(filterRows)
        place(scope, 282, 118, 242, 28)
        let reload = NSButton(image: NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: "刷新记录")!,
                              target: self, action: #selector(refresh))
        reload.isBordered = false
        reload.toolTip = "刷新记录"
        place(reload, 535, 117, 32, 30)
        let scroll = NSScrollView()
        scroll.borderType = .bezelBorder
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        place(scroll, left, 158, width, 277)
        table.style = .plain
        table.rowHeight = 27
        table.intercellSpacing = .init(width: 0, height: 1)
        table.allowsColumnReordering = false
        table.usesAlternatingRowBackgroundColors = true
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        for (id, name, width) in [("py", "拼音", 172), ("word", "字词", 166), ("source", "来源", 108), ("count", "保留次数", 90)] {
            let column = NSTableColumn(identifier: .init(id))
            column.title = name
            column.width = CGFloat(width)
            column.minWidth = 72
            column.resizingMask = [.autoresizingMask]
            table.addTableColumn(column)
        }
        table.setAccessibilityLabel("学习记录")
        table.dataSource = self
        table.delegate = self
        scroll.documentView = table
        empty.alignment = .center
        empty.textColor = .secondaryLabelColor
        place(empty, left, 298, width, 24)
        hint("学习记录以明文保存在这台 Mac 上。", 460)
        clear.target = self
        clear.action = #selector(confirmClear)
        clear.isEnabled = false
        place(clear, 318, 451, 154, 32)
        let done = NSButton(title: "完成", target: self, action: #selector(close))
        done.keyEquivalent = "\r"
        place(done, 484, 451, 86, 32)
    }

    @objc private func close() { window.performClose(nil) }
    @objc private func setEnabled() { LearningPreferences.enabled = toggle.state == .on }

    @objc private func refresh() {
        toggle.state = LearningPreferences.enabled ? .on : .off
        guard !clearing else { return }
        loading?.cancel()
        loading = Task { [weak self] in
            let result = await Task.detached(priority: .userInitiated) {
                Result { try LearningRow.load(in: xiaoqiuDataDirectory) }
            }.value
            guard let self, !Task.isCancelled else { return }
            self.loading = nil
            switch result {
            case .success(let values):
                self.records = values
                self.filterRows()
            case .failure:
                self.records = []
                self.filterRows()
                self.empty.stringValue = "无法读取学习记录，请检查文件权限后刷新。"
            }
        }
    }

    @objc private func filterRows() {
        switch scope.selectedSegment {
        case 1: rows = records.filter { $0.count != nil }
        case 2: rows = records.filter { $0.count == nil }
        default: rows = records
        }
        summary.stringValue = "学习记录 · \(rows.count.formatted()) 条"
        empty.stringValue = records.isEmpty ? "还没有学习记录" : "没有这一类记录"
        empty.isHidden = !rows.isEmpty
        clear.isEnabled = !clearing && !records.isEmpty
        table.reloadData()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let column = tableColumn, rows.indices.contains(row) else { return nil }
        let item = rows[row]
        let cell = tableView.makeView(withIdentifier: column.identifier, owner: self) as? NSTableCellView
            ?? NSTableCellView(frame: NSRect(x: 0, y: 0, width: column.width, height: tableView.rowHeight))
        if cell.textField == nil {
            let field = NSTextField(labelWithString: "")
            field.frame = NSRect(x: 4, y: 4, width: column.width - 8, height: 19)
            field.lineBreakMode = .byTruncatingTail
            field.autoresizingMask = [.width]
            cell.identifier = column.identifier
            cell.addSubview(field)
            cell.textField = field
        }
        let text: String
        switch column.identifier.rawValue {
        case "py": text = item.pinyin
        case "word": text = item.word
        case "source": text = item.count == nil ? "主动选词" : "以词定字"
        default: text = item.count.map { $0.formatted() } ?? "—"
        }
        cell.textField?.stringValue = text
        cell.toolTip = text
        return cell
    }

    @objc private func confirmClear() {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "清除全部学习记录？"
        alert.informativeText = "将永久清除所有「以词定字」和「主动选词」记录，包括当前筛选未显示的记录。个人词库和导入的词库会保留。"
        alert.addButton(withTitle: "取消")
        alert.addButton(withTitle: "清除全部").hasDestructiveAction = true
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertSecondButtonReturn else { return }
            self?.clearAll()
        }
    }

    private func clearAll() {
        loading?.cancel()
        clearing = true
        clear.isEnabled = false
        Task {
            let result = await Task.detached(priority: .userInitiated) {
                Result { try LearningHistory.clear(in: xiaoqiuDataDirectory) }
            }.value
            clearing = false
            if case .failure(let error) = result {
                NSAlert(error: error).beginSheetModal(for: window, completionHandler: nil)
            }
            refresh()
        }
    }
}
