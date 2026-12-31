import AppKit
import InputMethodKit

// The application handles the delete. We only tell Rust which part of its
// last commit survived, and only after verifying the actual edit in that client.
final class SelectionLearning {
    private static let editWindow = 2.5
    private static let quietPeriod = 1.2

    private struct Word {
        let token: UInt64
        let origin: Int              // UTF-16 position in the document
        var letters: ArraySlice<Character>  // indices in the original Chinese word
        var expectedCaret: Int?      // set only after a delete
        var deadline: TimeInterval

        mutating func remove(selection: NSRange, forward: Bool) -> Bool {
            var offsets = [origin]
            for letter in letters { offsets.append(offsets.last! + letter.utf16.count) }
            guard let i = offsets.firstIndex(of: selection.location),
                  selection.length >= 0, selection.length <= offsets.last! - selection.location,
                  let j = offsets.firstIndex(of: selection.location + selection.length) else { return false }
            let from = i == j && !forward ? i - 1 : i
            let to = i == j && forward ? j + 1 : j
            if from == 0 && to < letters.count {
                let tail = letters.dropFirst(to)
                // Forward delete doesn't move the caret. For repeated glyphs
                // a no-op could look like a successful deletion.
                if i == j && letters.starts(with: tail) { return false }
                letters = tail
            } else if from > 0 && to == letters.count {
                letters = letters.prefix(from)
            } else {
                return false // outside the word, interior gap, or deleted everything
            }
            expectedCaret = offsets[from]
            return true
        }
    }

    private let settle: (UInt64) -> Void
    private let confirm: (UInt64, Int, Int) -> Void
    private weak var client: IMKTextInput?
    private var bundle: String?
    private var word: Word?
    private var timer: DispatchSourceTimer?
    private var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    init(settle: @escaping (UInt64) -> Void = { _ in }, confirm: @escaping (UInt64, Int, Int) -> Void) {
        self.settle = settle
        self.confirm = confirm
    }
    deinit { timer?.cancel() }

    func reset() {
        if word != nil { timer?.schedule(deadline: .distantFuture) }
        word = nil
        client = nil
        bundle = nil
    }

    func committed(_ text: String, token: UInt64, client input: IMKTextInput, markedRange: NSRange? = nil) {
        reset()
        guard (2...3).contains(text.count), text.unicodeScalars.count == text.count,
              text.unicodeScalars.allSatisfy({ $0.properties.isIdeographic }) else { return }
        // IMK can queue insertText until the event returns. Prefer the
        // position of the preedit it is replacing over a possibly stale caret.
        let origin: Int
        if let markedRange, markedRange.location != NSNotFound, markedRange.length > 0 {
            guard markedRange.location >= 0, markedRange.location < Int.max - text.utf16.count else { return }
            origin = markedRange.location
        } else {
            let selection = input.selectedRange()
            guard selection.length == 0, selection.location != NSNotFound,
                  selection.location >= text.utf16.count else { return }
            origin = selection.location - text.utf16.count
        }
        client = input
        bundle = input.bundleIdentifier()
        word = Word(token: token, origin: origin, letters: Array(text)[...], deadline: now + Self.editWindow)
        schedule(Self.editWindow)
    }

    // Called before the host processes this key. Ordinary typing without a
    // deletion takes no document reads. Allow arrow keys for a leading trim.
    func key(_ event: NSEvent, client input: IMKTextInput) {
        guard var pending = word else { return }
        guard event.type == .keyDown, now <= pending.deadline,
              let client, (client as AnyObject) === (input as AnyObject),
              event.modifierFlags.intersection([.command, .control, .option, .capsLock]).isEmpty
        else { reset(); return }
        if pending.expectedCaret == nil && (event.keyCode == 123 || event.keyCode == 124) { return }
        guard !event.modifierFlags.contains(.shift), !event.isARepeat else { reset(); return }

        if event.keyCode == 51 || event.keyCode == 117 {
            guard let selection = verified(pending, in: input),
                  pending.remove(selection: selection, forward: event.keyCode == 117)
            else { reset(); return }
            pending.deadline = now + Self.quietPeriod
            word = pending
            schedule(Self.quietPeriod)
        } else if event.keyCode == 124, pending.expectedCaret == pending.origin,
                  let first = pending.letters.first, verified(pending, in: input) != nil {
            // After removing A from AB, moving past B is a normal way to
            // resume typing. Keep waiting so a subsequent delete can cancel.
            pending.expectedCaret = pending.origin + first.utf16.count
            word = pending
        } else if let chars = event.characters, chars.utf8.count == 1,
                  let byte = chars.utf8.first, (32...126).contains(byte) {
            finish()
        } else {
            reset()
        }
    }

    private func schedule(_ delay: TimeInterval) {
        if timer == nil {
            let source = DispatchSource.makeTimerSource(queue: .main)
            source.setEventHandler { [weak self] in
                guard let self, let pending = self.word else { return }
                let remaining = pending.deadline - self.now
                if remaining > 0 {
                    self.schedule(remaining)
                } else {
                    self.finish()
                    self.settle(pending.token)
                }
            }
            timer = source
            source.activate()
        }
        timer?.schedule(deadline: .now() + delay)
    }

    private func finish() {
        guard let pending = word, pending.expectedCaret != nil, now <= pending.deadline + 0.5,
              let client, verified(pending, in: client) != nil else { reset(); return }
        reset()
        confirm(pending.token, pending.letters.startIndex, pending.letters.count)
    }

    private func verified(_ pending: Word, in input: IMKTextInput) -> NSRange? {
        guard input.bundleIdentifier() == bundle else { return nil }
        let sel = input.selectedRange(), marked = input.markedRange()
        let expected = String(pending.letters)
        let range = NSRange(location: pending.origin, length: expected.utf16.count)
        guard marked.location == NSNotFound || marked.length == 0,
              sel.location >= pending.origin, sel.location <= NSMaxRange(range),
              sel.length >= 0, sel.length <= NSMaxRange(range) - sel.location else { return nil }
        if let caret = pending.expectedCaret, sel != NSRange(location: caret, length: 0) { return nil }
        var actual = NSRange(location: NSNotFound, length: 0)
        if let text = input.string(from: range, actualRange: &actual) {
            guard actual == range, text.utf16.elementsEqual(expected.utf16) else { return nil }
        } else {
            guard let rich = input.attributedSubstring(from: range), rich.length == range.length,
                  rich.string.utf16.elementsEqual(expected.utf16) else { return nil }
        }
        return word?.token == pending.token ? sel : nil
    }
}
