import Foundation
import LumennaApp
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Pairing this device with another of the person's: the app's pairing
/// (`ViewModel.devices.pairing`), which runs it and says each step, followed for the pairing
/// screen of the iPhone, the iPad and the Mac.
///
/// On one network both look, and find each other. On any other, one shows a code and the other
/// enters it. Either way both show the same three words, and only if the person says they match
/// on both does anything get paired. The words are asked in each platform's own alert (`put`),
/// whose safe answer, No, is the one a stray Return gives.
final class PairingModel: ObservableObject {
    let core: Core
    /// Every sentence and button, the core's. Another device finds this one on the network by
    /// itself: the system's responder advertises it.
    let words: LumennaApp.PairingWords
    /// What the pairing is doing, in the core's words.
    @Published private(set) var status: String
    /// This device's code, while it waits for the other to enter it.
    @Published private(set) var mine: String?
    /// The other device's code, typed or pasted. An empty one is never filled from the
    /// clipboard: nobody could tell it would, and it sent whatever happened to be copied.
    @Published var entered = ""
    /// Whether a way to pair can be chosen now: with none under way, or one that may be gone over
    /// from, and not while words are asked about or agreed to, the app's rule.
    @Published private(set) var open = true
    /// A count that moves when the status is worth moving to: a problem, a code to give, or why the
    /// question about the words closed by itself.
    @Published private(set) var newsworthy = 0

    /// Whether three words match: the core's question whole, the words in it, and the number it is
    /// answered with, which is that of the words shown whatever the app asks by then.
    struct Question: Equatable {
        let number: UInt32
        let words: String
    }

    /// Puts a question up, for `answer(_:matched:)`; one that comes to it late, `isUp` no longer
    /// says is up, and is not shown.
    var put: (Question) -> Void = { _ in }
    /// Takes the question down, answering nothing, and says once it has gone.
    var takeDown: (@escaping () -> Void) -> Void = { $0() }
    /// Says what cannot be done, in the core's words.
    var failed: (String) -> Void = { _ in }
    /// Closes the screen once a pairing begun here has ended.
    var finished: () -> Void = {}

    private let name: String
    /// Where what the person does goes: the app, but in a test.
    private let send: (LumennaApp.PairEvent) -> Void
    /// The question the app asks, the one on the screen, whether that one is going, and the one
    /// last answered, which the app may show for a turn more.
    private var asked: Question?
    private var up: Question?
    private var closing = false
    private var answered: UInt32?
    /// Whether a pairing began here, so its end closes the screen.
    private var began = false
    private var observer: NSObjectProtocol?

    /// `thisDevice` is how the core's sentences name it ("this iPhone"), `name` what the other
    /// device will call it.
    init(core: Core, thisDevice: String, name: String, send: ((LumennaApp.PairEvent) -> Void)? = nil) {
        self.core = core
        self.name = name
        self.send = send ?? { core.app.send(.devices(.pair($0))) }
        // Pairing's words come with the Devices page, shown here if it is not already.
        if core.app.current.view.devices == nil { core.app.send(.devices(.show)) }
        words = core.app.current.view.devices!.words
        status = words.intro
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    /// Opens the app's pairing, and follows it until `cancel`.
    func begin() {
        guard observer == nil else { return }
        if core.app.view.devices == nil { core.app.send(.devices(.show)) }
        send(.open(name))
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: core.app, queue: .main) { [weak self] _ in
            guard let self else { return }
            self.follow(self.core.app.view.devices?.pairing)
        }
    }

    /// Looks on this network for the other device, which looks too.
    func find() {
        began = true
        send(.find)
    }

    /// Waits for the other device, showing a code it can enter.
    func wait() {
        began = true
        send(.wait)
    }

    /// Pairs with the code typed or pasted in; an empty field asks for one. A code entered
    /// while this device looks or waits means the person chose the other way: the app gives that
    /// up and joins with the code once it has ended.
    func join() {
        let code = entered.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !code.isEmpty else { return failed(words.needCode) }
        began = true
        send(.code(code))
        send(.join)
    }

    /// Copies this device's code, which only Copy Code does: the clipboard is the person's.
    func copyCode() {
        guard let mine else { return }
        #if os(iOS)
        UIPasteboard.general.string = mine
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(mine, forType: .string)
        #endif
        Announcer.say(words.copied)
    }

    /// Leaving the screen, whatever way it is left: gives up a pairing under way, then the app's.
    func cancel() {
        guard let observer else { return }
        NotificationCenter.default.removeObserver(observer)
        self.observer = nil
        began = false
        asked = nil
        ask()
        send(.cancel)
        send(.cancel)
    }

    /// Whether question `number` is the one on the screen, not going.
    func isUp(_ number: UInt32) -> Bool { up?.number == number && !closing }

    /// The person's answer to question `number`. One the app took back is answered by nobody.
    func answer(_ number: UInt32, matched: Bool) {
        guard isUp(number) else { return }
        up = nil
        answered = number
        send(.answer(number: number, matched: matched))
        ask()
    }

    /// The app's pairing, onto the screen: what it is doing, this device's code, the words to
    /// compare; closed once it has paired, which the app says.
    func follow(_ pairing: LumennaApp.PairingView?) {
        let words = pairing?.words == nil ? nil : pairing?.matching
        asked = words.flatMap { words in pairing.map { Question(number: $0.number, words: words) } }
        if let pairing {
            let news = (pairing.problem != nil && pairing.status != status) || (pairing.mine != nil && mine == nil)
            if status != pairing.status { status = pairing.status }
            if mine != pairing.mine { mine = pairing.mine }
            if open != (!pairing.running || pairing.waiting) { open.toggle() }
            // While a question is up or going, its closing moves to the status, whatever it says.
            if news, up == nil { newsworthy += 1 }
        }
        ask()
        if pairing == nil, began {
            began = false
            finished()
        }
    }

    /// Has the question the app asks on the screen, once, and no other: one it took back is closed
    /// first, answering nothing, and the next comes only after that one has gone, since the
    /// platform drops an alert put up while another is going.
    private func ask() {
        guard !closing else { return }
        guard let up else {
            guard let asked, asked.number != answered else { return }
            self.up = asked
            return put(asked)
        }
        guard up.number != asked?.number else { return }
        closing = true
        // The app says why with this turn, which the closing would cut off.
        Announcer.hold()
        takeDown { [weak self] in
            guard let self else { return Announcer.release() }
            self.up = nil
            closing = false
            if asked == nil { newsworthy += 1 }
            ask()
            // Once VoiceOver has been moved, which is done as the screen is next drawn.
            DispatchQueue.main.async { DispatchQueue.main.async { Announcer.release() } }
        }
    }
}
