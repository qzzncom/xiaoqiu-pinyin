// xcrun swiftc -swift-version 5 macos/SelectionLearning.swift macos/tools/learning-test/main.swift -o .cache/learning-test && .cache/learning-test
// No input source switching, real client access, or keyboard event posting.
import AppKit
import InputMethodKit

final class Document: NSObject, IMKTextInput {
    var buffer = ""
    var selection = NSRange()
    var marked = NSRange(location: NSNotFound, length: NSNotFound)
    var bundle = "example.editor"
    var reads: [NSRange] = []
    var fallback = false
    var unavailable = false
    var staleRange = false

    func selectedRange() -> NSRange { selection }
    func markedRange() -> NSRange { marked }
    func bundleIdentifier() -> String? { bundle }
    func string(from span: NSRange, actualRange: NSRangePointer?) -> String? {
        reads.append(span)
        guard !fallback, !unavailable, NSMaxRange(span) <= buffer.utf16.count else { return nil }
        actualRange?.pointee = staleRange ? NSRange() : span
        return (buffer as NSString).substring(with: span)
    }
    func attributedSubstring(from span: NSRange) -> NSAttributedString? {
        guard !unavailable, NSMaxRange(span) <= buffer.utf16.count else { return nil }
        return NSAttributedString(string: (buffer as NSString).substring(with: span))
    }
    func length() -> Int { fatalError() }
    func insertText(_ s: Any?, replacementRange: NSRange) { fatalError() }
    func setMarkedText(_ s: Any?, selectionRange: NSRange, replacementRange: NSRange) { fatalError() }
    func characterIndex(for: NSPoint, tracking: IMKLocationToOffsetMappingMode, inMarkedRange: UnsafeMutablePointer<ObjCBool>?) -> Int { fatalError() }
    func attributes(forCharacterIndex: Int, lineHeightRectangle: UnsafeMutablePointer<NSRect>?) -> [AnyHashable: Any]? { fatalError() }
    func validAttributesForMarkedText() -> [Any]? { fatalError() }
    func overrideKeyboard(withKeyboardNamed: String?) { fatalError() }
    func selectMode(_ s: String?) { fatalError() }
    func supportsUnicode() -> Bool { fatalError() }
    func windowLevel() -> CGWindowLevel { fatalError() }
    func supportsProperty(_ property: TSMDocumentPropertyTag) -> Bool { fatalError() }
    func uniqueClientIdentifierString() -> String? { fatalError() }
    func firstRect(forCharacterRange: NSRange, actualRange: NSRangePointer?) -> NSRect { fatalError() }
}

let prefix = "前🙂", suffix = "后"
var doc = Document()
var results = [[Int]]()
let watcher = SelectionLearning { token, start, count in results.append([Int(token), start, count]) }

func select(_ position: Int, _ count: Int = 0) {
    doc.selection = NSRange(location: prefix.utf16.count + position, length: count)
}
func set(_ text: String, caret: Int? = nil) {
    doc.buffer = prefix + text + suffix
    select(caret ?? text.utf16.count)
}
func commit(_ text: String = "桦树") {
    results = []
    doc = Document()
    set(text)
    watcher.committed(text, token: 17, client: doc)
    precondition(doc.reads.isEmpty)
}
func key(_ code: UInt16, _ flags: NSEvent.ModifierFlags = [], _ target: Document? = nil) {
    let chars = code == 0 ? "a" : ""
    let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags,
                                 timestamp: ProcessInfo.processInfo.systemUptime,
                                 windowNumber: 0, context: nil, characters: chars,
                                 charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
    watcher.key(event, client: target ?? doc)
}
func expect(_ expected: [Int]? = nil, line: UInt = #line) {
    key(0)
    key(0)
    precondition(results == (expected.map { [$0] } ?? []), "line \(line): \(results)")
}

commit(); key(51); set("桦"); expect([17, 0, 1])
precondition(doc.reads == [NSRange(location: 3, length: 2), NSRange(location: 3, length: 1)])
commit("自行车"); key(51); set("自行"); expect([17, 0, 2])
commit("自行车"); key(51); set("自行"); key(51); set("自"); expect([17, 0, 1])
commit("自行车"); key(123, .shift); key(123, .shift); select(1, 2); key(51); set("自"); expect([17, 0, 1])
commit(); key(123); select(1); key(51); set("树", caret: 0); expect([17, 1, 1])
commit(); select(1); key(51); set("树", caret: 0); key(124); select(1); expect([17, 1, 1])
commit(); select(1); key(51); set("树", caret: 0); key(124); select(1); key(51); set(""); expect()
commit(); select(0, 1); key(51); set("树", caret: 0); expect([17, 1, 1])
commit(); key(123); key(123); select(0); key(117); set("树", caret: 0); expect([17, 1, 1])
commit(); key(123); select(1); key(117); set("桦"); expect([17, 0, 1])
commit("𠀀树"); doc.fallback = true; key(51); set("𠀀"); expect([17, 0, 1])
commit("𠀀树"); select(2); key(51); set("树", caret: 0); expect([17, 1, 1])
commit(); expect(); precondition(doc.reads.isEmpty)
commit(); key(51); set("桦"); key(51); set(""); expect()
commit(); select(0, 2); key(51); set(""); expect()
commit(); key(51); set("桦"); key(6, .command); set("桦树"); expect()
commit(); key(51); set("桦"); watcher.reset(); expect()
commit(); key(51); set("桦"); doc.bundle = "example.other"; expect()
commit(); key(51); set("桦"); key(0, [], Document()); expect()
commit(); key(51); set("桦"); doc.marked = NSRange(location: 3, length: 1); expect()
commit(); key(51); set("花"); expect()
commit(); set("花束"); key(51); set("桦"); expect()
commit(); key(51); expect()
commit(); doc.unavailable = true; key(51); set("桦"); expect()
commit(); doc.staleRange = true; key(51); set("桦"); expect()
commit(); key(51, .option); set("桦"); expect()
commit(); select(-1); key(51); set("桦"); expect()
commit("桦A"); key(51); set("桦"); expect()
commit("自行车"); select(1,1); key(51); set("自车"); expect()
commit(); select(6) // IMK still reports the old preedit length.
watcher.committed("桦树", token: 17, client: doc, markedRange: NSRange(location: 3, length: 6))
select(2); key(51); set("桦"); expect([17, 0, 1])
commit("桦树"); key(51); set("桦"); RunLoop.main.run(until: Date(timeIntervalSinceNow: 1.4))
precondition(results == [[17, 0, 1]])
commit(); RunLoop.main.run(until: Date(timeIntervalSinceNow: 2.7)); key(51); set("桦"); expect()
print("SelectionLearning PASS")

#if LEARNING_BRIDGE_TEST
// Exercise the real Rust library and the shipped dictionary in a throwaway
// profile. Only the input client is simulated, not the menu or persistence.
func bridgeTest() throws {
    let profile = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: profile) }
    let personal = profile.appendingPathComponent("phrases.tsv")
    let selected = profile.appendingPathComponent("selected.tsv")
    let phrase = "abc\t个人短语\n"
    try Data(phrase.utf8).write(to: personal)
    xq_init("dist/小秋拼音输入法.app/Contents/Resources", profile.path)
    let session = xq_session()!
    defer { xq_destroy(session) }
    struct State: Decodable {
        let items: [String]
        let commit: String
        let next: Bool
        let learningToken: UInt64?
    }
    func state(_ ptr: UnsafePointer<CChar>?) -> State {
        try! JSONDecoder().decode(State.self, from: Data(bytes: ptr!, count: strlen(ptr!)))
    }
    func type(_ raw: String) -> State {
        var result = state(xq_reset(session, 0))
        for letter in raw { result = state(xq_key(session, 0, String(letter), 0)) }
        return result
    }
    let initial = type("hua").items
    precondition(!initial.contains("桦"))
    print("hua before:", initial)
    for iteration in 1...2 {
        var page = type("huashu")
        while !page.items.contains("桦树") && page.next {
            page = state(xq_key(session, 121, "", 0))
        }
        guard let index = page.items.firstIndex(of: "桦树") else { fatalError("missing 桦树") }
        let output = state(xq_select(session, Int32(index)))
        let edit = SelectionLearning { token, start, length in
            precondition(xq_learn_retained(session, token, UInt32(start), UInt32(length)) == 1)
        }
        set(output.commit)
        edit.committed(output.commit, token: output.learningToken!, client: doc)
        func event(_ code: UInt16, _ chars: String) {
            edit.key(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: 0, context: nil, characters: chars, charactersIgnoringModifiers: chars,
                isARepeat: false, keyCode: code)!, client: doc)
            _ = xq_key(session, Int32(code), chars, 0)
        }
        event(51, "\u{7f}")
        set("桦")
        event(4, "h")
        let after = type("hua").items
        precondition(after[2 - iteration] == "桦")
        print("hua after \(iteration):", after)
    }
    let wanted = "hua\t桦\tlearn=2\n"
    for _ in 0..<100 where (try? String(contentsOf: selected, encoding: .utf8)) != wanted {
        Thread.sleep(forTimeInterval: 0.01)
    }
    precondition((try? String(contentsOf: selected, encoding: .utf8)) == wanted)
    xq_set_learning(session, 0)
    precondition(type("hua").items == initial)
    xq_set_learning(session, 1)
    precondition(type("hua").items.first == "桦")
    // Race an asynchronous save against the same clear used by the UI.
    _ = xq_select(session, 1)
    try LearningHistory.clear(in: profile)
    precondition(type("hua").items == initial)
    Thread.sleep(forTimeInterval: 0.1)
    precondition(!FileManager.default.fileExists(atPath: selected.path))
    precondition((try? String(contentsOf: personal, encoding: .utf8)) == phrase)
    print("SelectionLearning Rust bridge + clear PASS")
}
try bridgeTest()
#endif
