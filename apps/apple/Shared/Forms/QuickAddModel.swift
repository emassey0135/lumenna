import Foundation
import LumennaApp

/// The app's quick-add line (`ViewModel.line`) while a screen has it open: what was typed goes to
/// the app, and what the line will add, or why the app refused it, comes back. The screen stays,
/// with what was typed, until the app has added the line; the app itself says what it added, or why
/// not.
final class QuickAddModel: ObservableObject {
    /// What the line would add, the app's: everything worth saying before confirming, errors
    /// included. Nil while nothing is typed.
    @Published private(set) var readback: String?
    /// Why the app refused the line as it stands, in the readback's place until it is changed.
    @Published private(set) var refused: String?
    /// Whether there is anything to add, and it is not being added already.
    @Published private(set) var canAdd = false
    /// The line was added: the screen goes.
    var finished: () -> Void = {}
    /// What it shows changed, for a screen that is not SwiftUI's.
    var changed: () -> Void = {}

    private let app: AppModel
    private var text = ""
    /// Sent to be added, and not answered yet.
    private var adding = false
    /// Whether the line has been added or put away, so it is put away once.
    private var closed = false
    private var observer: NSObjectProtocol?

    init(app: AppModel) {
        self.app = app
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    /// Opens the line: the text it starts with, which is what the place shown adds (`#Work `), or
    /// nothing when it is `fresh`, asked for from anywhere.
    func open(fresh: Bool = false) -> String {
        closed = false
        if observer == nil {
            observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: app, queue: .main) { [weak self] _ in
                self?.update()
            }
        }
        app.send(.typing(.open))
        let start = fresh ? "" : app.current.view.line?.text ?? ""
        type(start)
        return start
    }

    /// `text` as it stands, the cursor at `cursor` (a UTF-16 offset), or at its end.
    func type(_ text: String, cursor: Int? = nil) {
        if text != self.text {
            refused = nil
            adding = false
        }
        self.text = text
        app.send(.typing(.text(text: text, cursor: TextOffsets.bytes(cursor ?? text.utf16.count, in: text))))
        update()
    }

    /// Adds the line.
    func add() {
        guard canAdd else { return }
        adding = true
        refused = nil
        app.send(.quickAdd(text))
        update()
    }

    /// Puts the line away in the app, unless it was added.
    func close() {
        guard !closed else { return }
        closed = true
        app.send(.typing(.close))
    }

    private func update() {
        guard !closed else { return }
        if adding {
            // As the app holds it now: a turn from before the line was sent may still be drawn.
            let view = app.current.view
            if let reason = view.addRefused {
                adding = false
                refused = reason
            } else if view.line == nil, !view.sidebar.isEmpty {
                // Added. Before the app has read its store its view holds nothing at all, no line
                // and no places: a line sent then is still on its way.
                closed = true
                finished()
                return
            }
        }
        let blank = text.trimmingCharacters(in: .whitespaces).isEmpty
        let read = blank ? nil : app.view.line?.readback
        if readback != read { readback = read }
        if canAdd != (!blank && !adding) { canAdd = !blank && !adding }
        changed()
    }
}
