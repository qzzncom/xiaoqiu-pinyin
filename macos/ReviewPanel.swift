import AppKit

// IMK owns the text and key handling. This window never obtains keyboard focus.
final class ReviewPanel: NSPanel {
    var action: (() -> Void)?
    var dismissed: (() -> Void)?
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    private let surface = ReviewSurface()
    private let change = NSTextField(labelWithString: "")
    private let applyButton = ReviewButton()
    private let dismissButton = ReviewButton()
    private let height: CGFloat = 46

    init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 200, height: 46),
                   styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        animationBehavior = .none
        isFloatingPanel = true
        level = NSWindow.Level(rawValue: Int(CGWindowLevelForKey(.popUpMenuWindow)) + 1)
        hidesOnDeactivate = false
        becomesKeyOnlyIfNeeded = true
        isOpaque = false
        hasShadow = true
        isReleasedWhenClosed = false
        backgroundColor = .clear
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .stationary]
        contentView = surface

        change.maximumNumberOfLines = 1
        change.lineBreakMode = .byTruncatingTail
        change.isSelectable = false
        surface.addSubview(change)
        surface.addSubview(applyButton)
        surface.addSubview(dismissButton)
        applyButton.target = self
        applyButton.action = #selector(accept)
        dismissButton.target = self
        dismissButton.action = #selector(dismissReview)
        dismissButton.setAccessibilityLabel("关闭纠错提示")
        dismissButton.toolTip = "关闭提示"
    }

    @objc private func accept() {
        orderOut(nil)
        action?()
    }

    @objc private func dismissReview() {
        orderOut(nil)
        dismissed?()
    }

    func show(before: String, after: String, automatic: Bool, anchor: NSRect) {
        guard before != after else { orderOut(nil); return }
        let valid = anchor != .zero && anchor.minX.isFinite && anchor.minY.isFinite
            && anchor.height.isFinite && (0...300).contains(anchor.height)
        let caret = valid ? anchor : NSRect(origin: NSEvent.mouseLocation, size: .zero)
        let screens = NSScreen.screens
        guard let screen = screens.first(where: { $0.frame.contains(caret.origin) }) ?? NSScreen.main else {
            orderOut(nil)
            return
        }

        let safe = screen.visibleFrame.insetBy(dx: 8, dy: 8)
        let limit = min(572, safe.width)
        let buttonWidth: CGFloat = 84
        let margin: CGFloat = 14
        let reserved = margin + 14 + buttonWidth + 36
        guard limit > reserved + 60, safe.height > height else { orderOut(nil); return }

        let preview = ReviewExcerpt(before: before, after: after)
        let text = preview.line(automatic: automatic, maxWidth: limit - reserved)
        change.attributedStringValue = text
        change.setAccessibilityLabel(text.string)
        let width = min(limit, ceil(text.size().width) + reserved)
        let below = caret.minY - 6 - height
        let above = caret.maxY + 6
        let y = below >= safe.minY ? below : above
        let frame = NSRect(x: min(max(caret.minX - margin, safe.minX), safe.maxX - width).rounded(),
                           y: min(max(y, safe.minY), safe.maxY - height).rounded(), width: width, height: height)
        setFrame(frame, display: false, animate: false)
        let labelHeight = ceil(change.intrinsicContentSize.height)
        change.frame = NSRect(x: margin - 2, y: ((height - labelHeight) / 2).rounded(),
                              width: width - reserved + 4, height: labelHeight)
        let caption = automatic ? "Esc  撤销" : "Tab  采用"
        applyButton.caption = caption
        applyButton.setAccessibilityLabel(caption)
        applyButton.frame = NSRect(x: width - buttonWidth - 36, y: 7, width: buttonWidth, height: 32)
        dismissButton.frame = NSRect(x: width - 32, y: 10, width: 26, height: 26)
        surface.needsDisplay = true
        if !isVisible { orderFrontRegardless() }
        invalidateShadow()
    }
}

// Trim common text by grapheme cluster, so the first change stays in view even
// when it occurs at the end of a long passage or adjacent to an emoji.
private struct ReviewExcerpt {
    let left: [Character]
    let right: [Character]
    let start: Int
    let tail: Int

    init(before: String, after: String) {
        let a = Array(before), b = Array(after)
        let common = min(a.count, b.count)
        var prefix = 0, suffix = 0
        while prefix < common && a[prefix] == b[prefix] { prefix += 1 }
        while suffix < common - prefix && a[a.count - 1 - suffix] == b[b.count - 1 - suffix] { suffix += 1 }
        left = a
        right = b
        start = prefix
        tail = suffix
    }

    func line(automatic: Bool, maxWidth: CGFloat) -> NSAttributedString {
        let note = automatic ? "已纠正" : "建议"
        let small = NSFont.systemFont(ofSize: 12, weight: .medium)
        let regular = NSFont.systemFont(ofSize: 15)
        let emphasis = NSFont.systemFont(ofSize: 15, weight: .semibold)
        let result = NSMutableAttributedString(string: "")

        func add(_ text: String, _ font: NSFont, _ color: NSColor, underline: Bool = false, strike: Bool = false) {
            var attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
            if underline { attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            if strike { attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            result.append(NSAttributedString(string: text, attributes: attrs))
        }
        func display(_ part: ArraySlice<Character>) -> String {
            String(part.map { $0.isNewline ? "↵" : $0 == "\t" ? "⇥" : $0 })
        }
        func snippet(_ value: [Character], new: Bool, radius: Int, cap: Int) {
            let lo = max(0, start - radius)
            let end = value.count - tail
            let hi = min(value.count, end + radius)
            if lo > 0 && radius > 0 { add("…", small, .secondaryLabelColor) }
            add(display(value[lo..<start]), regular, .labelColor)
            let changed = value[start..<end]
            let segment: String
            if changed.isEmpty {
                segment = "∅"
            } else if changed.count > cap {
                let head = (cap + 1) / 2
                segment = display(changed.prefix(head)) + "…" + display(changed.suffix(cap - head))
            } else {
                segment = display(changed)
            }
            add(segment, new ? emphasis : regular, new ? ReviewSurface.ink : .labelColor,
                underline: !automatic && new, strike: automatic && !new && !changed.isEmpty)
            add(display(value[end..<hi]), regular, .labelColor)
            if hi < value.count && radius > 0 { add("…", small, .secondaryLabelColor) }
        }
        // Measure actual glyph widths rather than assuming one cell per scalar.
        for (radius, cap) in [(3, 12), (2, 9), (1, 7), (0, 6), (0, 4), (0, 2), (0, 1)] {
            result.mutableString.setString("")
            if maxWidth > 168 { add(note + "   ", small, .secondaryLabelColor) }
            snippet(left, new: false, radius: radius, cap: cap)
            add("  →  ", regular, .secondaryLabelColor)
            snippet(right, new: true, radius: radius, cap: cap)
            if result.size().width <= maxWidth { break }
        }
        return result
    }
}

private final class ReviewSurface: NSView {
    static let ink = NSColor(name: nil) { appearance in
        let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        return dark ? NSColor(srgbRed: 0.52, green: 0.79, blue: 1.0, alpha: 1)
                    : NSColor(srgbRed: 0.02, green: 0.31, blue: 0.66, alpha: 1)
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 12, yRadius: 12)
        NSColor.windowBackgroundColor.setFill()
        path.fill()
        NSColor.labelColor.withAlphaComponent(0.17).setStroke()
        path.stroke()
    }
}

private final class ReviewButton: NSButton {
    var caption: String? { didSet { hovered = false; needsDisplay = true } }
    private var hovered = false
    private var area: NSTrackingArea?

    init() {
        super.init(frame: .zero)
        title = ""
        isBordered = false
        focusRingType = .none
        _ = sendAction(on: .leftMouseDown)
    }

    required init?(coder: NSCoder) { nil }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let next = NSTrackingArea(rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self)
        addTrackingArea(next)
        area = next
    }

    override func mouseEntered(with event: NSEvent) { hovered = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { hovered = false; needsDisplay = true }

    override func draw(_ dirtyRect: NSRect) {
        let shape = NSBezierPath(roundedRect: bounds, xRadius: 8, yRadius: 8)
        if let caption {
            ReviewSurface.ink.withAlphaComponent(hovered ? 0.18 : 0.10).setFill()
            shape.fill()
            let title = NSAttributedString(string: caption, attributes: [
                .font: NSFont.systemFont(ofSize: 13, weight: .medium), .foregroundColor: ReviewSurface.ink
            ])
            let size = title.size()
            title.draw(at: NSPoint(x: (bounds.midX - size.width / 2).rounded(),
                                   y: (bounds.midY - size.height / 2).rounded()))
        } else {
            if hovered { NSColor.quaternaryLabelColor.setFill(); shape.fill() }
            let cross = NSBezierPath()
            cross.lineWidth = 1.6
            cross.lineCapStyle = .round
            for offset: CGFloat in [-4, 4] {
                cross.move(to: NSPoint(x: bounds.midX - 4, y: bounds.midY + offset))
                cross.line(to: NSPoint(x: bounds.midX + 4, y: bounds.midY - offset))
            }
            NSColor.secondaryLabelColor.setStroke()
            cross.stroke()
        }
    }
}
