import AppKit
import UniformTypeIdentifiers

// Parsing, indexing and exporting run in a short-lived helper. Only the current
// page and a small import preview are kept in the settings window.
private enum LexiconTool {
    struct Group: Decodable {
        let id, name: String
        let enabled: Bool
        let count: Int
        var extra: Bool { id != "personal" && id != "selected" }
    }
    struct Row: Decodable {
        let word, py: String
        let freq: Int
        var fields: [String: Any] { ["word": word, "py": py, "freq": freq] }
    }
    struct Page: Decodable {
        let id: String
        let total: Int
        let groups: [Group]
        let rows: [Row]
    }
    struct Preview: Decodable {
        let name, format, token: String
        let count, skipped, duplicates, conflicts: Int
        let rows: [Row]
    }
    struct Change: Decodable { let id, message: String }
    struct Failure: LocalizedError {
        let errorDescription: String?
        init(_ message: String) { errorDescription = message }
    }

    static func call(_ request: Data, directory: URL) throws -> Data {
        let task = Process(), input = Pipe(), output = Pipe()
        task.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/lexicon")
        task.arguments = [directory.path]
        task.standardInput = input
        task.standardOutput = output
        try task.run()
        let writer = input.fileHandleForWriting
        defer { if task.isRunning { task.terminate() } }
        try writer.write(contentsOf: request)
        try writer.close()
        let data = try output.fileHandleForReading.readToEnd() ?? Data()
        task.waitUntilExit()
        struct Status: Decodable { let ok: Bool; let error: String? }
        guard let status = try? JSONDecoder().decode(Status.self, from: data) else {
            throw Failure("词库工具没有返回结果。请重新打开词库管理。")
        }
        guard status.ok, task.terminationStatus == 0 else {
            throw Failure(status.error ?? "未能完成词库操作。")
        }
        return data
    }
}

@MainActor
final class LexiconManager: NSObject, NSWindowDelegate, NSTableViewDelegate, NSTableViewDataSource {
    private typealias Row = LexiconTool.Row
    private typealias Group = LexiconTool.Group
    private static var current: LexiconManager?
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 860, height: 546),
                                  styleMask: [.titled, .closable, .miniaturizable],
                                  backing: .buffered, defer: true)
    private let sidebar = NSTableView(), words = NSTableView()
    private let title = NSTextField(labelWithString: "")
    private let hint = NSTextField(labelWithString: "")
    private let search = NSSearchField()
    private let empty = NSTextField(wrappingLabelWithString: "")
    private let status = NSTextField(labelWithString: "")
    private let pages = NSTextField(labelWithString: "")
    private let spinner = NSProgressIndicator()
    private let importButton = NSButton(title: "导入词库…", target: nil, action: nil)
    private let exportButton = NSButton(title: "导出…", target: nil, action: nil)
    private let reload = NSButton(image: NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: "刷新")!,
                                  target: nil, action: nil)
    private let add = NSButton(title: "添加词条…", target: nil, action: nil)
    private let edit = NSButton(title: "编辑…", target: nil, action: nil)
    private let delete = NSButton(title: "删除", target: nil, action: nil)
    private let toggle = NSButton(title: "停用", target: nil, action: nil)
    private let remove = NSButton(title: "移除词库…", target: nil, action: nil)
    private let prev = NSButton(title: "上一页", target: nil, action: nil)
    private let next = NSButton(title: "下一页", target: nil, action: nil)
    private var groups: [Group] = []
    private var rows: [Row] = []
    private let limit = 100
    private var id = "personal", offset = 0, total = 0
    private var working = false, changingList = false, needsSearch = false
    private var group: Group? { groups.first { $0.id == id } }
    private var selection: [Row] { words.selectedRowIndexes.compactMap { rows.indices.contains($0) ? rows[$0] : nil } }
    private var preview: ImportSheet?

    static func show() {
        let manager = current ?? LexiconManager()
        current = manager
        NSApp.activate(ignoringOtherApps: true)
        manager.window.makeKeyAndOrderFront(nil)
        if !manager.working && manager.window.attachedSheet == nil { manager.load() }
    }

    private override init() {
        super.init()
        window.title = "词库管理"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        buildWindow()
    }

    static var busy: Bool { current?.working == true }
    func windowShouldClose(_ sender: NSWindow) -> Bool { !working }
    func windowWillClose(_ notification: Notification) { Self.current = nil }

    private final class Form: NSView {
        override var isFlipped: Bool { true }
        func place(_ view: NSView, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
            view.frame = NSRect(x: x, y: y, width: w, height: h)
            addSubview(view)
        }
        func subtitle(_ field: NSTextField, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat) {
            field.font = .systemFont(ofSize: 12)
            field.textColor = .secondaryLabelColor
            field.lineBreakMode = .byTruncatingTail
            place(field, x, y, width, 20)
        }
        func button(_ b: NSButton, _ action: Selector, _ owner: AnyObject,
                    _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
            b.target = owner
            b.action = action
            b.bezelStyle = .rounded
            place(b, x + 3, y, w - 6, 32)
        }
    }

    private func buildWindow() {
        let view = Form(frame: window.contentView!.bounds)
        window.contentView = view
        let background = NSVisualEffectView()
        background.material = .sidebar
        view.place(background, 0, 0, 212, 546)
        let line = NSBox()
        line.boxType = .separator
        view.place(line, 211, 0, 1, 546)
        let section = NSTextField(labelWithString: "本机词库")
        view.subtitle(section, 19, 20, 140)
        section.font = .systemFont(ofSize: 12, weight: .semibold)
        view.button(reload, #selector(refresh), self, 166, 12, 32)
        reload.isBordered = false
        reload.toolTip = "刷新词库"
        let list = NSScrollView()
        view.place(list, 4, 49, 204, 436)
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.drawsBackground = false
        sidebar.backgroundColor = .clear
        sidebar.style = .sourceList
        sidebar.headerView = nil
        sidebar.rowHeight = 49
        sidebar.allowsEmptySelection = false
        sidebar.setAccessibilityLabel("词库列表")
        let column = NSTableColumn(identifier: .init("library"))
        column.width = 182
        sidebar.addTableColumn(column)
        sidebar.delegate = self
        sidebar.dataSource = self
        list.documentView = sidebar
        view.button(toggle, #selector(toggleGroup), self, 12, 498, 74)
        view.button(remove, #selector(removeGroup), self, 87, 498, 112)

        title.font = .systemFont(ofSize: 20, weight: .semibold)
        title.lineBreakMode = .byTruncatingTail
        view.place(title, 236, 18, 375, 29)
        view.subtitle(hint, 236, 50, 598)
        view.button(importButton, #selector(chooseFile), self, 628, 15, 118)
        view.button(exportButton, #selector(export), self, 748, 15, 94)
        search.placeholderString = "搜索词条或拼音"
        search.setAccessibilityLabel("搜索词条或拼音")
        search.target = self
        search.action = #selector(filter)
        search.sendsSearchStringImmediately = false
        view.place(search, 236, 84, 310, 26)
        view.button(add, #selector(addRow), self, 570, 81, 112)
        view.button(edit, #selector(editRow), self, 682, 81, 83)
        view.button(delete, #selector(deleteRows), self, 765, 81, 77)

        let scroll = NSScrollView()
        view.place(scroll, 236, 126, 600, 336)
        scroll.borderType = .bezelBorder
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        words.style = .plain
        words.rowHeight = 27
        words.usesAlternatingRowBackgroundColors = true
        words.allowsMultipleSelection = true
        words.allowsColumnReordering = false
        words.intercellSpacing = .init(width: 0, height: 1)
        words.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        for (key, label, width) in [("word", "词条", 222), ("py", "拼音", 255), ("freq", "词频", 121)] {
            let column = NSTableColumn(identifier: .init(key))
            column.title = label
            column.width = CGFloat(width)
            column.minWidth = 75
            column.resizingMask = [.autoresizingMask]
            words.addTableColumn(column)
        }
        words.target = self
        words.doubleAction = #selector(editRow)
        words.delegate = self
        words.dataSource = self
        words.setAccessibilityLabel("词条列表")
        scroll.documentView = words
        empty.alignment = .center
        empty.textColor = .secondaryLabelColor
        view.place(empty, 286, 286, 500, 54)

        pages.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        pages.textColor = .secondaryLabelColor
        view.place(pages, 236, 480, 390, 22)
        view.button(prev, #selector(earlier), self, 664, 471, 88)
        view.button(next, #selector(later), self, 754, 471, 88)
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        view.place(spinner, 236, 511, 16, 16)
        view.subtitle(status, 258, 510, 578)
        updateButtons()
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === sidebar ? groups.count : rows.count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === sidebar {
            guard groups.indices.contains(row) else { return nil }
            let item = groups[row]
            let cell = NSTableCellView(frame: NSRect(x: 0, y: 0, width: 176, height: 49))
            let icon = item.extra ? "books.vertical" : item.id == "personal" ? "person" : "clock"
            let image = NSImageView(frame: NSRect(x: 4, y: 14, width: 21, height: 21))
            image.image = NSImage(systemSymbolName: icon, accessibilityDescription: nil)
            let name = NSTextField(labelWithString: item.name)
            name.lineBreakMode = .byTruncatingTail
            name.font = .systemFont(ofSize: 13, weight: .medium)
            name.frame = NSRect(x: 33, y: 24, width: 139, height: 18)
            let detail = NSTextField(labelWithString: "\(item.count.formatted()) 条" +
                                    (item.extra ? (item.enabled ? "  ·  已启用" : "  ·  已停用") : ""))
            detail.font = .systemFont(ofSize: 11)
            detail.textColor = .secondaryLabelColor
            detail.frame = NSRect(x: 33, y: 7, width: 139, height: 16)
            for field in [name, detail] { field.autoresizingMask = [.width] }
            cell.toolTip = item.name
            cell.addSubview(image)
            cell.addSubview(name)
            cell.addSubview(detail)
            cell.textField = name
            cell.imageView = image
            return cell
        }
        guard let column = tableColumn, rows.indices.contains(row) else { return nil }
        let key = column.identifier
        let item = rows[row]
        let cell = (words.makeView(withIdentifier: key, owner: self) as? NSTableCellView)
            ?? NSTableCellView(frame: NSRect(x: 0, y: 0, width: column.width, height: words.rowHeight))
        if cell.textField == nil {
            let field = NSTextField(labelWithString: "")
            field.frame = NSRect(x: 4, y: 4, width: column.width - 8, height: 19)
            field.autoresizingMask = [.width]
            field.lineBreakMode = .byTruncatingTail
            cell.identifier = key
            cell.addSubview(field)
            cell.textField = field
        }
        let text = key.rawValue == "word" ? item.word : key.rawValue == "py" ? item.py : item.freq.formatted()
        cell.textField?.stringValue = text
        cell.toolTip = text
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !changingList else { return }
        if notification.object as? NSTableView === sidebar, groups.indices.contains(sidebar.selectedRow) {
            let target = groups[sidebar.selectedRow].id
            if target != id && !working { load(target, reset: true) }
        } else { updateButtons() }
    }

    private func updateButtons() {
        let writable = group != nil && id != "selected"
        window.standardWindowButton(.closeButton)?.isEnabled = !working
        sidebar.isEnabled = !working
        words.isEnabled = !working
        reload.isEnabled = !working
        importButton.isEnabled = !working
        exportButton.isEnabled = !working && (group?.count ?? 0) > 0
        for button in [remove, toggle] {
            button.isHidden = group?.extra != true
            button.isEnabled = !working
        }
        toggle.title = group?.enabled == true ? "停用" : "启用"
        add.isEnabled = !working && writable
        edit.isEnabled = !working && writable && words.numberOfSelectedRows == 1
        delete.isEnabled = !working && writable && words.numberOfSelectedRows > 0
        prev.isEnabled = !working && offset > 0
        next.isEnabled = !working && offset + limit < total
    }

    private func feedback(_ text: String, failure: Bool = false) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = failure ? .systemRed : .secondaryLabelColor
    }

    private func request<T: Decodable>(_ json: [String: Any], _ activity: String,
                                        done: @escaping (T) -> Void) {
        guard !working else { return }
        working = true
        updateButtons()
        spinner.startAnimation(nil)
        feedback(activity)
        let directory = xiaoqiuDataDirectory
        Task {
            do {
                let data = try JSONSerialization.data(withJSONObject: json)
                let reply = try await Task.detached(priority: .userInitiated) {
                    try LexiconTool.call(data, directory: directory)
                }.value
                guard Self.current === self else { return }
                let result = try JSONDecoder().decode(T.self, from: reply)
                working = false
                spinner.stopAnimation(nil)
                feedback("")
                done(result)
            } catch {
                working = false
                spinner.stopAnimation(nil)
                guard Self.current === self else { return }
                feedback(error.localizedDescription, failure: true)
                preview?.showFailure(error.localizedDescription)
                syncSidebar()
            }
            updateButtons()
            if needsSearch && !working && preview == nil { filter() }
        }
    }

    private func syncSidebar() {
        changingList = true
        defer { changingList = false }
        sidebar.reloadData()
        if let index = groups.firstIndex(where: { $0.id == id }) {
            sidebar.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            sidebar.scrollRowToVisible(index)
        }
    }

    private func load(_ target: String? = nil, reset: Bool = false, message: String = "") {
        if reset { search.stringValue = ""; offset = 0; needsSearch = false }
        let query = search.stringValue
        let start = offset
        request(["op":"list", "id":target ?? id, "q":query, "offset":start, "limit":limit],
                "正在读取词库…") { (page: LexiconTool.Page) in
            self.groups = page.groups
            self.id = page.id
            self.rows = page.rows
            self.total = page.total
            if start > 0 && page.total <= start {
                self.offset = max(0, (page.total - 1) / self.limit * self.limit)
                self.load(message: message)
                return
            }
            self.syncSidebar()
            self.title.stringValue = self.group?.name ?? ""
            self.title.toolTip = self.title.stringValue
            self.words.tableColumns.last?.title = page.id == "selected" ? "导出词频" : "词频"
            switch page.id {
            case "personal": self.hint.stringValue = "个人词条优先显示。导入时合并已有词条，导出为可恢复的 TSV 文件。"
            case "selected": self.hint.stringValue = "自动记录手动选择的词条。此处只读，可导出后再导入个人词库。"
            default: self.hint.stringValue = self.group?.enabled == true
                ? "此词库已启用。停用后将保留本机词条。"
                : "此词库已停用。启用后，词条会重新参与输入。"
            }
            self.words.deselectAll(nil)
            self.words.reloadData()
            if !page.rows.isEmpty { self.words.scrollRowToVisible(0) }
            self.empty.isHidden = !page.rows.isEmpty
            self.empty.stringValue = !query.isEmpty ? "没有匹配的词条" : page.id == "selected"
                ? "还没有选词记录" : "还没有词条\n点击「导入词库…」迁移搜狗个人词库，或手动添加常用短语。"
            let count = page.total.formatted()
            self.pages.stringValue = page.total == 0 ? "共 0 条" :
                "共 \(count) 条     第 \(start / self.limit + 1) / \((page.total + self.limit - 1) / self.limit) 页"
            self.feedback(message)
        }
    }

    @objc private func refresh() { load() }
    @objc private func earlier() { offset = max(0, offset - limit); load() }
    @objc private func later() { offset += limit; load() }
    @objc private func filter() {
        needsSearch = working
        if !working { offset = 0; load() }
    }

    private func change(_ json: [String: Any], reset: Bool = false) {
        request(json, "正在保存并更新词库索引…") { (result: LexiconTool.Change) in
            self.load(result.id, reset: reset || result.id != self.id, message: result.message)
        }
    }

    @objc private func toggleGroup() {
        guard let group, group.extra else { return }
        change(["op":"toggle", "id":id, "enabled":!group.enabled])
    }

    private func confirm(_ question: String, _ detail: String, action: String, request: [String: Any]) {
        let alert = NSAlert()
        alert.messageText = question
        alert.informativeText = detail
        alert.addButton(withTitle: "取消")
        alert.addButton(withTitle: action).hasDestructiveAction = true
        alert.beginSheetModal(for: window) { result in
            if result == .alertSecondButtonReturn { self.change(request) }
        }
    }

    @objc private func removeGroup() {
        guard let group, group.extra else { return }
        confirm("移除“\(group.name)”？", "将从本机移除此词库的 \(group.count.formatted()) 条词条。若只想暂停使用，请选择“停用”。",
                action: "移除词库", request: ["op":"remove", "id":id])
    }

    @objc private func deleteRows() {
        let items = selection
        guard let first = items.first, id != "selected" else { return }
        let what = items.count == 1 ? "“\(first.word)”" : "所选的 \(items.count) 条词条"
        confirm("删除\(what)？", "只从当前词库删除。", action: "删除",
                request: ["op":"delete", "id":id, "rows":items.map(\.fields)])
    }

    @objc private func addRow() { editor(nil) }
    @objc private func editRow() {
        guard id != "selected", words.numberOfSelectedRows == 1, let item = selection.first else { return }
        editor(item)
    }

    private func editor(_ original: Row?) {
        let alert = NSAlert()
        alert.messageText = original == nil ? "添加词条" : "编辑词条"
        alert.informativeText = "拼音可用空格分隔音节，也可填简拼。相同拼音下，词频越高越靠前。"
        let fields = Form(frame: NSRect(x: 0, y: 0, width: 368, height: 119))
        let word = NSTextField(string: original?.word ?? "")
        let py = NSTextField(string: original?.py ?? "")
        let freq = NSTextField(string: String(original?.freq ?? 1000))
        for (index, item) in [("词条", word, "小秋拼音"), ("拼音", py, "xiao qiu pin yin"),
                              ("词频", freq, "1 到 10000000 的整数")].enumerated() {
            let (label, field, example) = item
            let y = CGFloat(index * 38)
            fields.place(NSTextField(labelWithString: label), 0, y + 4, 50, 20)
            field.setAccessibilityLabel(label)
            field.placeholderString = example
            fields.place(field, 50, y, 314, 25)
        }
        word.nextKeyView = py
        py.nextKeyView = freq
        alert.accessoryView = fields
        alert.window.initialFirstResponder = word
        alert.addButton(withTitle: "保存")
        alert.addButton(withTitle: "取消")
        let target = id
        alert.beginSheetModal(for: window) { result in
            guard result == .alertFirstButtonReturn else { return }
            let row = Row(word: word.stringValue, py: py.stringValue, freq: Int(freq.stringValue) ?? 0)
            var json: [String: Any] = ["op":"put", "id":target, "row":row.fields]
            if let original { json["old"] = original.fields }
            self.change(json, reset: original == nil)
        }
    }

    @objc private func export() {
        guard let group else { return }
        let save = NSSavePanel()
        save.title = "导出词库"
        save.prompt = "导出"
        save.message = "导出“\(group.name)”的全部 \(group.count.formatted()) 条词条，包含拼音、词条和词频。"
        save.nameFieldStringValue = group.name.replacingOccurrences(of: "/", with: "-") + ".tsv"
        save.allowedContentTypes = [.tabSeparatedText]
        save.beginSheetModal(for: window) { response in
            guard response == .OK, let url = save.url else { return }
            self.request(["op":"export", "id":group.id, "path":url.path], "正在导出词库…") {
                (result: LexiconTool.Change) in self.feedback(result.message)
            }
        }
    }

    @objc private func chooseFile() {
        let open = NSOpenPanel()
        open.title = "导入词库"
        open.prompt = "预览"
        open.message = "支持搜狗个人词库（SGPU v3 .bin 或文本）、细胞词库（.scel）、TXT、TSV、CSV 和 Rime 词库。"
        open.allowedContentTypes = ["bin", "scel", "txt", "tsv", "csv", "yaml", "yml"].compactMap { UTType(filenameExtension: $0) }
        open.canChooseDirectories = false
        open.allowsMultipleSelection = false
        open.beginSheetModal(for: window) { response in
            guard response == .OK, let url = open.url else { return }
            let ext = url.pathExtension.lowercased()
            let separate = ["scel", "yaml", "yml"].contains(ext)
            let target = separate ? "new" : (ext == "bin" || self.id == "selected" ? "personal" : self.id)
            let sheet = ImportSheet(url: url, groups: self.groups, target: target, owner: self)
            self.preview = sheet
            self.window.beginSheet(sheet.panel)
            self.previewFile()
        }
    }

    @MainActor private final class ImportSheet {
        let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 512, height: 434),
                            styleMask: [.titled], backing: .buffered, defer: true)
        let url: URL
        let destination = NSPopUpButton()
        let name = NSTextField()
        let policy = NSPopUpButton()
        let summary = NSTextField(wrappingLabelWithString: "")
        let examples = NSTextField(wrappingLabelWithString: "")
        let accept = NSButton(title: "确认导入", target: nil, action: nil)
        var token: String?
        var target: String { destination.selectedItem?.representedObject as? String ?? "new" }

        init(url: URL, groups: [Group], target: String, owner: LexiconManager) {
            self.url = url
            panel.title = "导入预览"
            panel.isReleasedWhenClosed = false
            panel.hidesOnDeactivate = false
            let view = Form(frame: panel.contentView!.bounds)
            panel.contentView = view
            let source = NSTextField(labelWithString: url.lastPathComponent)
            source.font = .systemFont(ofSize: 16, weight: .semibold)
            source.lineBreakMode = .byTruncatingMiddle
            source.toolTip = url.path
            view.place(source, 24, 17, 464, 24)
            let targets = [("new", "新建独立词库")] +
                groups.filter { $0.id != "selected" }.map { ($0.id, "合并到“\($0.name)”") }
            for (id, label) in targets {
                let item = NSMenuItem(title: label, action: nil, keyEquivalent: "")
                item.representedObject = id
                destination.menu?.addItem(item)
                if id == target { destination.select(item) }
            }
            destination.target = owner
            destination.action = #selector(previewFile)
            name.placeholderString = "输入新词库名称"
            policy.addItems(withTitles: ["保留较高的词频", "保留原有词频", "使用导入的词频"])
            for (i, entry) in [("导入到", destination as NSControl), ("词库名称", name), ("重复词条", policy)].enumerated() {
                let y = CGFloat(55 + 37 * i)
                view.place(NSTextField(labelWithString: entry.0), 24, y + 5, 84, 20)
                entry.1.setAccessibilityLabel(entry.0)
                view.place(entry.1, 112, y, 376, 27)
            }
            let divider = NSBox()
            divider.boxType = .separator
            view.place(divider, 24, 176, 464, 1)
            summary.maximumNumberOfLines = 3
            summary.lineBreakMode = .byTruncatingTail
            view.place(summary, 24, 192, 464, 65)
            examples.textColor = .secondaryLabelColor
            examples.font = .systemFont(ofSize: 12)
            examples.maximumNumberOfLines = 5
            examples.lineBreakMode = .byTruncatingTail
            view.place(examples, 24, 261, 464, 104)
            let cancel = NSButton(title: "取消", target: nil, action: nil)
            cancel.keyEquivalent = "\u{1b}"
            accept.keyEquivalent = "\r"
            view.button(cancel, #selector(cancelImport), owner, 294, 381, 85)
            view.button(accept, #selector(importFile), owner, 380, 381, 114)
        }

        func showFailure(_ message: String) {
            destination.isEnabled = true
            summary.textColor = .systemRed
            summary.stringValue = message
            summary.toolTip = message
        }
    }

    @objc private func previewFile() {
        guard let sheet = preview else { return }
        sheet.token = nil
        sheet.destination.isEnabled = false
        sheet.accept.isEnabled = false
        sheet.name.isEnabled = false
        sheet.policy.isEnabled = false
        sheet.summary.textColor = .secondaryLabelColor
        sheet.summary.stringValue = "正在检查文件和重复词条…"
        sheet.examples.stringValue = ""
        request(["op":"preview", "id":sheet.target, "path":sheet.url.path], "正在读取词库文件…") {
            (result: LexiconTool.Preview) in
            guard self.preview === sheet else { return }
            sheet.token = result.token
            sheet.accept.isEnabled = result.count > 0
            sheet.destination.isEnabled = true
            sheet.name.isEnabled = sheet.target == "new"
            sheet.policy.isEnabled = result.conflicts > 0
            if sheet.target == "new" {
                sheet.name.stringValue = result.name
            } else {
                sheet.name.stringValue = self.groups.first { $0.id == sheet.target }?.name ?? ""
            }
            sheet.summary.textColor = .labelColor
            sheet.summary.toolTip = nil
            sheet.summary.stringValue =
                "\(result.format)    ·    有效词条 \(result.count.formatted()) 条\n" +
                "文件内合并重复词 \(result.duplicates.formatted()) 条，跳过 \(result.skipped.formatted()) 条。\n" +
                "目标词库中有 \(result.conflicts.formatted()) 条词条与拼音均相同的记录。"
            sheet.examples.stringValue = result.rows.prefix(5).map {
                "\($0.word.prefix(16))     \($0.py.prefix(28))     词频 \($0.freq.formatted())"
            }.joined(separator: "\n")
        }
    }

    @objc private func cancelImport() {
        if let sheet = preview { window.endSheet(sheet.panel) }
        preview = nil
    }

    @objc private func importFile() {
        guard let sheet = preview, let token = sheet.token else { return }
        let name = sheet.name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if sheet.target == "new" && (name.isEmpty || name.unicodeScalars.count > 100 || groups.contains { $0.name == name }) {
            sheet.showFailure("请填写 1 到 100 个字符的名称。名称已存在时可更名，或选择合并到已有词库。")
            sheet.name.selectText(nil)
            return
        }
        let policy = ["higher", "keep", "replace"][sheet.policy.indexOfSelectedItem]
        cancelImport()
        change(["op":"import", "id":sheet.target, "path":sheet.url.path, "name":name,
                "token":token, "policy":policy], reset: true)
    }
}
