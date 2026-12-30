import AppKit

// Non-activating controls keep the insertion point in the host application.
private final class Choice: NSButton {
    var onChoose: (() -> Void)?
    private var hover = false
    private var active = false
    private var grid = false
    private var number = ""
    private var word = ""
    private var forward: Bool?
    private var tracking: NSTrackingArea?

    private static let textFont = NSFont.systemFont(ofSize: 17, weight: .regular)
    private static let digitFont = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)

    init() {
        super.init(frame: .zero)
        title = ""
        isBordered = false
        focusRingType = .none
        target = self
        action = #selector(choose)
        _ = sendAction(on: .leftMouseDown)
        wantsLayer = true
    }

    required init?(coder: NSCoder) { nil }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @objc private func choose() { onChoose?() }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let old = tracking { removeTrackingArea(old) }
        let area = NSTrackingArea(rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) { hover = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { hover = false; needsDisplay = true }

    func setWord(_ text: String, slot: Int, selected: Bool, grid: Bool = false, numbered: Bool = true) -> CGFloat {
        forward = nil
        self.grid = grid
        number = slot < 0 || !numbered ? "" : String(slot % 5 + 1)
        active = selected
        word = text
        hover = false
        isEnabled = slot >= 0
        toolTip = grid ? text : nil
        let label = grid ? "第 \(slot / 5 + 1) 行，第 \(slot % 5 + 1) 个" : number
        setAccessibilityLabel(label + " " + word)
        needsDisplay = true
        return ceil((text as NSString).size(withAttributes: [.font: Self.textFont]).width) + (number.isEmpty && !grid ? 24 : 35)
    }

    func setPageButton(forward: Bool, enabled: Bool) {
        let name = forward ? "下一页" : "上一页"
        self.forward = forward
        setAccessibilityLabel(name)
        hover = false
        isEnabled = enabled
        active = false
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let fill: NSColor = active ? .controlAccentColor : hover && isEnabled ? .quaternaryLabelColor : .clear
        fill.setFill()
        NSBezierPath(roundedRect: bounds, xRadius: 7, yRadius: 7).fill()
        if let forward {
            let dx: CGFloat = forward ? 2.2 : -2.2
            let arrow = NSBezierPath()
            arrow.lineWidth = 1.7
            arrow.lineCapStyle = .round
            arrow.lineJoinStyle = .round
            arrow.move(to: NSPoint(x: bounds.midX - dx, y: bounds.midY - 4.4))
            arrow.line(to: NSPoint(x: bounds.midX + dx, y: bounds.midY))
            arrow.line(to: NSPoint(x: bounds.midX - dx, y: bounds.midY + 4.4))
            (isEnabled ? NSColor.secondaryLabelColor : NSColor.quaternaryLabelColor).setStroke()
            arrow.stroke()
            return
        }
        let foreground: NSColor = active ? .white : .labelColor
        let text = word as NSString
        let size = text.size(withAttributes: [.font: Self.textFont])
        let prefix: CGFloat = number.isEmpty ? 0 : 14
        let start = grid ? max(8, floor((bounds.width - size.width - prefix) / 2)) : 9
        if !number.isEmpty {
            let digitColor = grid ? NSColor.labelColor.withAlphaComponent(0.8) : .secondaryLabelColor
            let digits: [NSAttributedString.Key: Any] = [
                .font: Self.digitFont, .foregroundColor: active ? NSColor.white.withAlphaComponent(0.85) : digitColor
            ]
            (number as NSString).draw(at: NSPoint(x: start, y: (bounds.height - (number as NSString).size(withAttributes: digits).height) / 2),
                                      withAttributes: digits)
        }
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingMiddle
        let attrs: [NSAttributedString.Key: Any] = [.font: Self.textFont, .foregroundColor: foreground, .paragraphStyle: paragraph]
        let height = ceil(size.height)
        let x: CGFloat = grid ? start + prefix : (number.isEmpty ? 12 : 23)
        text.draw(in: NSRect(x: x, y: (bounds.height - height) / 2, width: bounds.width - x - 9, height: height + 1),
                  withAttributes: attrs)
    }
}

// One lightweight backdrop for the row shortcuts, selected row and key hint.
// Individual candidates remain non-activating controls, including in the grid.
private final class GridGuide: NSView {
    var rows = 0
    var selectedRow = 0
    var hint = ""

    override func draw(_ dirtyRect: NSRect) {
        let accent = NSColor.controlAccentColor
        for row in 0..<rows {
            let y = bounds.height - 23 - CGFloat(row) * 36
            let current = row == selectedRow
            if current {
                accent.withAlphaComponent(0.12).setFill()
                NSBezierPath(roundedRect: NSRect(x: 5, y: y - 17, width: bounds.width - 10, height: 34),
                             xRadius: 8, yRadius: 8).fill()
            }
            let rect = NSRect(x: 10, y: y - 11, width: 22, height: 22)
            (current ? accent : NSColor.quaternaryLabelColor).setFill()
            NSBezierPath(roundedRect: rect, xRadius: 6, yRadius: 6).fill()
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold),
                .foregroundColor: current ? NSColor.white : .labelColor
            ]
            let digit = String(row + 1) as NSString
            let size = digit.size(withAttributes: attrs)
            digit.draw(at: NSPoint(x: rect.midX - size.width / 2, y: y - size.height / 2), withAttributes: attrs)
        }
        NSColor.separatorColor.setFill()
        NSRect(x: 10, y: 33, width: bounds.width - 20, height: 0.5).fill()
        (hint as NSString).draw(at: NSPoint(x: 12, y: 9), withAttributes: [
            .font: NSFont.systemFont(ofSize: 12, weight: .medium), .foregroundColor: NSColor.labelColor.withAlphaComponent(0.83)
        ])
    }
}

final class CandidateBar: NSPanel {
    private let background = NSVisualEffectView()
    private var choices = [Choice]()
    private var guide: GridGuide?
    private let back = Choice()
    private let forward = Choice()
    private var previousScroll: TimeInterval = 0
    var choose: ((Int) -> Void)?
    var page: ((Bool) -> Void)?

    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 90, height: 44), styleMask: [.borderless, .nonactivatingPanel],
                   backing: .buffered, defer: true)
        animationBehavior = .none
        level = NSWindow.Level(rawValue: Int(CGWindowLevelForKey(.popUpMenuWindow)) + 1)
        isFloatingPanel = true
        isOpaque = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        becomesKeyOnlyIfNeeded = true
        backgroundColor = .clear
        hasShadow = true
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .stationary]
        background.material = .popover
        background.blendingMode = .behindWindow
        background.state = .active
        background.wantsLayer = true
        background.layer?.cornerRadius = 12
        background.layer?.cornerCurve = .continuous
        background.layer?.masksToBounds = true
        background.layer?.borderWidth = 0.5
        contentView = background
        addChoices(upTo: 5)
        background.addSubview(back)
        background.addSubview(forward)
        back.onChoose = { [weak self] in self?.page?(false) }
        forward.onChoose = { [weak self] in self?.page?(true) }
    }

    private func addChoices(upTo count: Int) {
        while choices.count < count {
            let slot = choices.count
            let button = Choice()
            background.addSubview(button)
            button.onChoose = { [weak self] in self?.choose?(slot) }
            choices.append(button)
        }
    }

    override func scrollWheel(with event: NSEvent) {
        guard event.momentumPhase.isEmpty, abs(event.scrollingDeltaY) > 0.4, event.timestamp - previousScroll > 0.18 else { return }
        previousScroll = event.timestamp
        let next = event.scrollingDeltaY < 0
        if !(next ? forward : back).isHidden && (next ? forward : back).isEnabled { page?(next) }
    }

    func present(_ words: [String], selection: Int, prev: Bool, next: Bool, anchor: NSRect,
                 message: Bool = false, expanded: Bool = false, choosingColumn: Bool = false) {
        guard !words.isEmpty else { orderOut(nil); return }
        let pointer = NSEvent.mouseLocation
        let valid = anchor.minX.isFinite && anchor.minY.isFinite && anchor.height.isFinite &&
                    anchor != .zero && anchor.height < 300
        let caret = valid ? anchor : NSRect(origin: pointer, size: .zero)
        guard let screen = NSScreen.screens.first(where: { $0.frame.contains(caret.origin) }) ?? NSScreen.main else { return }
        let safe = screen.visibleFrame.insetBy(dx: 8, dy: 8)
        let grid = expanded && !message
        let count = min(words.count, grid ? 25 : 5)
        addChoices(upTo: count)
        for i in choices.indices { choices[i].isHidden = i >= count }
        guide?.isHidden = !grid
        back.isHidden = !prev && !next
        forward.isHidden = back.isHidden
        back.setPageButton(forward: false, enabled: prev)
        forward.setPageButton(forward: true, enabled: next)
        if grid {
            layoutGrid(words, count: count, selection: selection, choosingColumn: choosingColumn,
                       limit: min(safe.width, min(980, max(600, screen.frame.width * 0.62))),
                       caret: caret, safe: safe)
        } else {
            layoutStrip(words, count: count, selection: selection, message: message,
                        limit: min(safe.width, max(580, screen.frame.width * 0.46)), caret: caret, safe: safe)
        }
        background.layer?.borderColor = NSColor.labelColor.withAlphaComponent(0.16).cgColor
        if !isVisible { orderFrontRegardless() }
        invalidateShadow()
    }

    private func position(width w: CGFloat, height h: CGFloat, caret: NSRect, safe: NSRect) {
        let below = caret.minY - h - 5
        let y = below >= safe.minY ? below : caret.maxY + 5
        let frame = NSRect(x: max(safe.minX, min(caret.minX - 5, safe.maxX - w)).rounded(),
                           y: max(safe.minY, min(y, safe.maxY - h)).rounded(), width: w, height: h)
        setFrame(frame, display: false, animate: false)
    }

    private func layoutStrip(_ words: [String], count: Int, selection: Int, message: Bool,
                             limit: CGFloat, caret: NSRect, safe: NSRect) {
        let controls: CGFloat = back.isHidden ? 0 : 50
        let maxLine = limit - 10 - controls
        var x: CGFloat = 0
        var row = 0
        var widest: CGFloat = 0
        var cells = [(Choice, CGFloat, Int, CGFloat)]()
        for slot in 0..<count {
            let choice = choices[slot]
            let natural = choice.setWord(words[slot], slot: message ? -1 : slot, selected: slot == selection)
            let width = min(maxLine, natural)
            if x > 0 && x + width > maxLine { row += 1; x = 0 }
            cells.append((choice, x, row, width))
            widest = max(widest, x + width)
            x += width + 2
        }
        let w = widest + 10 + controls
        let h = 44 + 36 * CGFloat(row)
        position(width: w, height: h, caret: caret, safe: safe)
        for (choice, offset, line, width) in cells {
            choice.frame = NSRect(x: 5 + offset, y: h - 39 - CGFloat(line) * 36, width: width, height: 34)
        }
        if controls > 0 {
            back.frame = NSRect(x: w - 51, y: h - 39, width: 23, height: 34)
            forward.frame = NSRect(x: w - 28, y: h - 39, width: 23, height: 34)
        }
    }

    private func layoutGrid(_ words: [String], count: Int, selection: Int, choosingColumn: Bool,
                            limit: CGFloat, caret: NSRect, safe: NSRect) {
        let backdrop = guide ?? GridGuide()
        if guide == nil {
            background.addSubview(backdrop, positioned: .below, relativeTo: choices.first)
            guide = backdrop
        }
        let rows = (count + 4) / 5
        let selectedRow = selection / 5
        let digits = choosingColumn ? min(5, count - selectedRow * 5) : rows
        let range = digits > 1 ? "1–\(digits)" : "1"
        let hint = choosingColumn ? "第 \(selectedRow + 1) 行   ·   按 \(range) 选词" : "按 \(range) 选行"
        backdrop.hint = hint + "   ·   空格确认"
        backdrop.rows = rows
        backdrop.selectedRow = selectedRow
        backdrop.setAccessibilityLabel(backdrop.hint)

        // Reserve the space for column digits in both phases. Widths never
        // jump when a row is selected. Share spare width among long columns.
        var widths = [CGFloat](repeating: 57, count: 5)
        for i in 0..<count {
            let natural = choices[i].setWord(words[i], slot: i, selected: i == selection, grid: true,
                                             numbered: choosingColumn && i / 5 == selectedRow)
            widths[i % 5] = max(widths[i % 5], natural)
        }
        var remaining = limit - 51
        for (rank, i) in widths.indices.sorted(by: { widths[$0] < widths[$1] }).enumerated() {
            widths[i] = min(widths[i], floor(remaining / CGFloat(5 - rank)))
            remaining -= widths[i]
        }
        let w = 51 + widths.reduce(0, +)
        let h = CGFloat(rows) * 36 + 42
        position(width: w, height: h, caret: caret, safe: safe)
        backdrop.frame = background.bounds
        backdrop.needsDisplay = true
        var x: CGFloat = 38
        for i in 0..<count {
            if i % 5 == 0 { x = 38 }
            let width = widths[i % 5]
            choices[i].frame = NSRect(x: x, y: h - 40 - CGFloat(i / 5) * 36, width: width, height: 34)
            x += width + 2
        }
        back.frame = NSRect(x: w - 57, y: 3, width: 25, height: 27)
        forward.frame = NSRect(x: w - 30, y: 3, width: 25, height: 27)
    }
}
