import AppKit

/// Both the input method and the stand-alone settings app display their
/// bundled notices offline. This window does not start an inference session.
@MainActor
final class XiaoqiuCredits: NSObject {
    static let shared = XiaoqiuCredits()
    private let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 540, height: 496),
                                styleMask: [.titled, .closable], backing: .buffered, defer: true)
    private let sections = NSSegmentedControl(labels: ["模型来源", "模型许可", "词库署名"],
                                               trackingMode: .selectOne, target: nil, action: nil)
    private let body = NSTextView()
    private let documents = ["model/NOTICE.txt", "model/LICENSE-GPL3.txt", "Lexicon-NOTICE.txt"]

    private override init() {
        super.init()
        panel.title = "关于小秋拼音输入法"
        panel.isReleasedWhenClosed = false
        panel.hidesOnDeactivate = false
        panel.center()
        guard let view = panel.contentView else { return }
        let icon = NSImageView(frame: NSRect(x: 20, y: 404, width: 64, height: 64))
        icon.image = NSApp.applicationIconImage
        view.addSubview(icon)
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let title = NSTextField(labelWithString: "小秋拼音输入法  " + version)
        title.font = .systemFont(ofSize: 19, weight: .semibold)
        title.frame = NSRect(x: 96, y: 450, width: 420, height: 26)
        view.addSubview(title)
        let website = URL(string: "https://qzzn.com/tools/ime")!
        let developer = NSTextField(labelWithAttributedString: NSAttributedString(
            string: "开发者网站  qzzn.com/tools/ime",
            attributes: [.link: website, .font: NSFont.systemFont(ofSize: 13),
                         .foregroundColor: NSColor.linkColor, .underlineStyle: NSUnderlineStyle.single.rawValue]
        ))
        developer.isSelectable = true
        developer.allowsEditingTextAttributes = true
        developer.toolTip = website.absoluteString
        developer.sizeToFit()
        developer.setFrameOrigin(NSPoint(x: 96, y: 425))
        view.addSubview(developer)
        let source = NSTextField(labelWithString: "内置模型  Nova GPT-2 v1  ·  © Nova contributors  ·  GPL-3.0")
        source.font = .systemFont(ofSize: 12)
        source.textColor = .secondaryLabelColor
        source.frame = NSRect(x: 96, y: 396, width: 430, height: 20)
        view.addSubview(source)
        sections.target = self
        sections.action = #selector(displaySection)
        sections.frame = NSRect(x: 20, y: 340, width: 500, height: 34)
        sections.segmentDistribution = .fillEqually
        view.addSubview(sections)
        let scroll = NSScrollView(frame: NSRect(x: 22, y: 22, width: 496, height: 304))
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        body.frame = NSRect(origin: .zero, size: scroll.contentSize)
        body.textContainerInset = NSSize(width: 10, height: 10)
        body.isEditable = false
        body.isSelectable = true
        body.isHorizontallyResizable = false
        body.isVerticallyResizable = true
        body.autoresizingMask = [.width]
        body.textContainer?.widthTracksTextView = true
        scroll.documentView = body
        view.addSubview(scroll)
    }

    func show() {
        sections.selectedSegment = 0
        displaySection()
        NSApp.activate(ignoringOtherApps: true)
        panel.makeKeyAndOrderFront(nil)
    }

    @objc private func displaySection() {
        let file = documents[sections.selectedSegment]
        let text = Bundle.main.resourceURL.flatMap {
            try? String(contentsOf: $0.appendingPathComponent(file), encoding: .utf8)
        } ?? "无法读取随附说明文件 " + file
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 3
        let attr = NSMutableAttributedString(string: text, attributes: [
            .font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.textColor,
            .paragraphStyle: paragraph
        ])
        let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
        for match in detector?.matches(in: text, range: NSRange(location: 0, length: attr.length)) ?? [] {
            if let link = match.url, link.scheme == "https" {
                attr.addAttribute(.link, value: link, range: match.range)
            }
        }
        body.textStorage?.setAttributedString(attr)
        body.setSelectedRange(NSRange(location: 0, length: 0))
        body.scrollToBeginningOfDocument(nil)
    }
}
