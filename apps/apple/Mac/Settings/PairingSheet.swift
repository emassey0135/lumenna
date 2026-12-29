import AppKit
import LumennaApp
import SwiftUI

/// Pairing this Mac with another of the person's devices: the shared pairing screen
/// (`PairingScreen` over `PairingModel`) in a sheet, hosted by a view that steps out of
/// VoiceOver's tree.
final class PairingSheet: NSViewController {
    private let model: PairingModel

    private init(core: Core) {
        model = PairingModel(core: core, thisDevice: Wording.thisDevice, name: LumennaApp.deviceNamed(host: Host.current().localizedName ?? "", device: .mac))
        super.init(nibName: nil, bundle: nil)
        title = model.words.title
        model.failed = { [weak self] message in self?.view.window?.showFailure(message) }
        model.finished = { [weak self] in self?.endSheet() }
        model.put = { [weak self] question in self?.put(question) }
        model.takeDown = { [weak self] gone in self?.clear(then: gone) ?? gone() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    static func present(on window: NSWindow, core: Core) {
        let screen = PairingSheet(core: core)
        let sheet = NSWindow(contentViewController: screen)
        sheet.title = screen.model.words.title
        // Closed by any way, which gives up.
        window.beginSheet(sheet) { _ in screen.model.cancel() }
    }

    override func loadView() {
        view = FlatHostingView(rootView: PairingScreen(model: model, close: { [weak self] in self?.endSheet() }))
        model.begin()
    }

    /// Asks whether the words match, once nothing else is over the sheet: a sheet begun over
    /// another waits behind it, unseen.
    private func put(_ question: PairingModel.Question) {
        clear { [weak self] in
            guard let self, model.isUp(question.number), let window = view.window else { return }
            let alert = NSAlert()
            let said = model.words
            alert.messageText = said.matchTitle
            alert.informativeText = question.words
            // No is first, so the default: a stray Return never pairs.
            alert.addButton(withTitle: said.matchNo)
            alert.addButton(withTitle: said.matchYes)
            alert.beginSheetModal(for: window) { [weak self] response in
                // Taken back, it is ended with neither button's answer.
                switch response {
                case .alertFirstButtonReturn: self?.model.answer(question.number, matched: false)
                case .alertSecondButtonReturn: self?.model.answer(question.number, matched: true)
                default: break
                }
            }
        }
    }

    /// Takes down whatever is over the sheet, answering nothing, and goes on once it has gone.
    private func clear(then: @escaping () -> Void) {
        guard let window = view.window, let over = window.attachedSheet else { return then() }
        window.endSheet(over, returnCode: .abort)
        DispatchQueue.main.async { [weak self] in self?.clear(then: then) ?? then() }
    }

    private func endSheet() {
        guard let sheet = view.window, let parent = sheet.sheetParent else { return }
        parent.endSheet(sheet)
    }
}
