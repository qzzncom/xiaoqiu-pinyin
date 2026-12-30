import AppKit
import InputMethodKit

// Only the contiguous block committed by this session can be reviewed.
// An editing/navigation key, a change of selection, or a different client
// invalidates a pending job. The model never reads a pre-existing document.
final class DocumentReview {
    enum Command: Int32 {
        case reset, recent, paragraph, poll, apply, undo, decline, snapshot, cancel, disable, enable
    }
    struct State: Decodable {
        var before: String?
        var after: String?
        var automatic: Bool?
        var started: Bool?
        var veto: Bool?
        var from: String?
        var to: String?
    }
    private let session: UnsafeMutableRawPointer
    private weak var client: IMKTextInput?
    private var clientBundle: String?
    private var caret: Int?
    private var epoch = 0
    private var wanted: State?
    private var panel: ReviewPanel?
    private var timer: Timer?
    private var lastInput = TimeInterval(0)
    private(set) var inserting = false
    private static let defaultsKey = "disableContextReview"
    private(set) var enabled = !UserDefaults.standard.bool(forKey: defaultsKey)

    init(_ session: UnsafeMutableRawPointer) {
        self.session = session
        if !enabled { call(.disable) }
    }

    deinit {timer?.invalidate()}

    @discardableResult
    private func call(_ command:Command) -> State? {
        guard let p=xq_review(session,command.rawValue) else {return nil}
        return try? JSONDecoder().decode(State.self,from:Data(bytes:p,count:strlen(p)))
    }
    func setEnabled(_ value:Bool) {
        UserDefaults.standard.set(!value, forKey:Self.defaultsKey)
        updateEnabled(value)
    }
    private func updateEnabled(_ value: Bool) {
        reset()
        enabled=value
        call(value ? .enable:.disable)
    }
    // Each IMK client has its own controller, while the setting is global.
    @discardableResult
    func syncEnabled() -> Bool {
        let preference = !UserDefaults.standard.bool(forKey:Self.defaultsKey)
        if enabled != preference {updateEnabled(preference)}
        return enabled
    }
    private func stop() {
        epoch &+= 1
        timer?.invalidate()
        timer=nil
        wanted=nil
        panel?.orderOut(nil)
    }
    func reset() {
        stop()
        client=nil; clientBundle=nil; caret=nil
        call(.reset)
    }
    func dismiss() {
        if wanted != nil {call(.decline)}
        stop()
    }

    // Called synchronously before forwarding the hardware event to the engine.
    func key(_ event:NSEvent, client input:IMKTextInput, composing:Bool) -> Bool {
        guard syncEnabled() else {return false}
        let plain=event.modifierFlags.intersection([.command,.control,.option,.shift,.capsLock]).isEmpty
        if !composing, let change=wanted, plain, sameClient(input) {
            if event.keyCode==53 {
                if change.automatic==true {return act()}
                dismiss()
                return true
            }
            if event.keyCode==48 && change.automatic==false {return act()}
        }
        stop()
        if !composing {
            let sel=input.selectedRange()
            let now=ProcessInfo.processInfo.systemUptime
            if sel.location==NSNotFound || sel.length != 0 {
                reset()
                return false
            }
            if let previous=caret, previous != sel.location || !sameClient(input) || now-lastInput>100 {
                reset()
            }
            client=input
            clientBundle=input.bundleIdentifier()
            caret=sel.location
            lastInput=now
        }
        return false
    }

    func committed(_ string:String,composing:Bool) {
        guard enabled,!string.isEmpty, let base=caret,base>=0,base<Int.max-string.utf16.count else {return}
        caret=base+string.utf16.count
        lastInput=ProcessInfo.processInfo.systemUptime
        if !composing { after(0.47) { $0.begin(false) } }
    }

    private func sameClient(_ target:IMKTextInput) -> Bool {
        guard let previous=client, (previous as AnyObject) === (target as AnyObject) else{return false}
        return target.bundleIdentifier()==clientBundle
    }

    private func after(_ delay:TimeInterval,_ task:@escaping(DocumentReview)->Void) {
        timer?.invalidate()
        let serial=epoch
        let item=Timer(timeInterval:delay,repeats:false){[weak self] _ in
            guard let self, self.epoch==serial else{return}
            self.timer=nil
            task(self)
        }
        timer=item
        RunLoop.main.add(item,forMode:.common)
    }

    private func begin(_ paragraph:Bool) {
        guard syncEnabled(),let target=client,sameClient(target),
              call(paragraph ? .paragraph:.recent)?.started==true else{return}
        // Allows up to 12 s for the local reranker and the optional 60 s
        // Clef deadline. Any further keystroke still cancels polling at once.
        let deadline=ProcessInfo.processInfo.systemUptime+75
        after(0.04){$0.checkResult(paragraph,deadline)}
    }
    private func checkResult(_ paragraph:Bool,_ deadline:TimeInterval) {
        guard syncEnabled() else { return }
        guard ProcessInfo.processInfo.systemUptime < deadline else {call(.cancel);return}
        guard let proposal=call(.poll) else {
            after(paragraph ? 0.075:0.033){$0.checkResult(paragraph,deadline)}
            return
        }
        if proposal.veto == true {return}
        guard let before=proposal.before, let afterText=proposal.after,
              !before.isEmpty, before != afterText, before.utf16.count==afterText.utf16.count else {
            if !paragraph { after(0.85){$0.begin(true)} }
            return
        }
        guard let (target,range)=verified(before) else {reset();return}
        let automatic=proposal.automatic==true
        let anchor=rect(target,range:range)
        if automatic && !replace(before,afterText,undo:false) {reset();return}
        let panel=self.panel ?? ReviewPanel()
        self.panel=panel
        wanted=proposal
        panel.action={ [weak self] in _=self?.act() }
        panel.dismissed={ [weak self] in self?.dismiss() }
        panel.show(before:proposal.from ?? before,after:proposal.to ?? afterText,automatic:automatic,anchor:anchor)
        after(7.5){$0.dismiss()}
    }

    private func rect(_ target:IMKTextInput,range:NSRange)->NSRect {
        // Use the same line-height rectangle as the candidate bar. For some
        // IMK clients firstRect begins at the top of the line, over the text.
        var cursor=NSRect.zero
        _=target.attributes(forCharacterIndex:0,lineHeightRectangle:&cursor)
        if cursor != .zero && cursor.minX.isFinite && cursor.minY.isFinite && cursor.height<240 {return cursor}
        var actual=NSRange()
        return target.firstRect(forCharacterRange:NSRange(location:NSMaxRange(range),length:0),actualRange:&actual)
    }

    private func verified(_ snapshot:String) -> (IMKTextInput,NSRange)? {
        guard syncEnabled(), let target=client, sameClient(target), let end=caret else {return nil}
        // IMK can return {NSNotFound, NSNotFound} for an absent marked range.
        let marked=target.markedRange()
        guard end>=snapshot.utf16.count,(marked.location==NSNotFound || marked.length==0),
              target.selectedRange()==NSRange(location:end,length:0) else {return nil}
        let range=NSRange(location:end-snapshot.utf16.count,length:snapshot.utf16.count)
        var actual=NSRange(location:NSNotFound,length:0)
        let read=target.string(from:range,actualRange:&actual)
        if let observed=read {
            guard actual==range, observed.utf16.elementsEqual(snapshot.utf16) else {return nil}
            return (target, range)
        }
        guard let rich=target.attributedSubstring(from:range),rich.length==range.length,
              rich.string.utf16.elementsEqual(snapshot.utf16) else {return nil}
        return (target,range)
    }

    @discardableResult
    private func act()->Bool {
        guard let change=wanted,let before=change.before,let afterText=change.after else{return false}
        let undo=change.automatic==true
        let ok=undo ? replace(afterText,before,undo:true) : replace(before,afterText,undo:false)
        if ok {stop()} else {reset()}
        return ok
    }

    private func replace(_ old:String,_ new:String,undo:Bool)->Bool {
        guard let (target,span)=verified(old),old.utf16.count==new.utf16.count else{return false}
        // IMK leaves the insertion point after the replacement. Replace just
        // the changed suffix through the previous caret, preserving its position.
        let common=zip(old.utf16,new.utf16).prefix{$0.0==$0.1}.count
        let range=NSRange(location:span.location+common,length:span.length-common)
        let text=(new as NSString).substring(from:common)
        guard range.length>0, text.utf16.count==range.length else{return false}
        inserting=true
        defer {inserting=false}
        target.insertText(text,replacementRange:range)
        return call(undo ? .undo:.apply)?.before==new
    }
}
