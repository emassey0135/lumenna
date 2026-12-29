import LumennaApp
import SwiftUI
import UIKit

/// Pairing this phone with another of the person's devices: the shared pairing screen
/// (`PairingScreen` over `PairingModel`, the Mac's too) under UIKit's bar, pushed from Devices.
final class PairingViewController: UIHostingController<PairingScreen> {
    let model: PairingModel

    /// `send` takes what the person does in a test, which pairs with nobody.
    init(core: Core, send: ((LumennaApp.PairEvent) -> Void)? = nil) {
        let model = PairingModel(core: core, thisDevice: Wording.thisDevice, name: UIDevice.current.name, send: send)
        self.model = model
        super.init(rootView: PairingScreen(model: model))
        title = model.words.title
        model.failed = { [weak self] message in self?.showFailure(message) }
        model.finished = { [weak self] in
            guard let self, self.navigationController?.topViewController === self else { return }
            self.navigationController?.popViewController(animated: true)
        }
        model.put = { [weak self] question in self?.put(question) }
        model.takeDown = { [weak self] gone in self?.clear(then: gone) ?? gone() }
    }

    @available(*, unavailable)
    required dynamic init?(coder: NSCoder) { fatalError("not used") }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        model.begin()
    }

    // Left by any way: back, another tab, another page beside the iPad's list, a widget's launch. A
    // swipe back that is let go again leaves nothing, so not as it begins to go.
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        model.cancel()
    }

    /// Asks whether the words match, in the system's alert, once nothing else is over the screen:
    /// UIKit drops an alert put up over another, or while one is coming or going. No is the
    /// preferred answer, which Return gives on a hardware keyboard.
    private func put(_ question: PairingModel.Question) {
        clear { [weak self] in
            guard let self, model.isUp(question.number) else { return }
            let said = model.words
            let alert = UIAlertController(title: said.matchTitle, message: question.words, preferredStyle: .alert)
            let no = UIAlertAction(title: said.matchNo, style: .cancel) { [weak self] _ in
                self?.model.answer(question.number, matched: false)
            }
            alert.addAction(no)
            alert.addAction(UIAlertAction(title: said.matchYes, style: .default) { [weak self] _ in
                self?.model.answer(question.number, matched: true)
            })
            alert.preferredAction = no
            present(alert, animated: true)
        }
    }

    /// Takes down whatever is over the screen, answering nothing, and goes on once it has gone. One
    /// coming or going cannot be taken down until it has come or gone.
    private func clear(then: @escaping () -> Void) {
        guard let over = presentedViewController else { return then() }
        guard !over.isBeingPresented, !over.isBeingDismissed else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.clear(then: then) ?? then() }
            return
        }
        over.dismiss(animated: true) { [weak self] in self?.clear(then: then) ?? then() }
    }
}
