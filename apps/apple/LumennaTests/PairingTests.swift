import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// The pairing screen as the app's pairing goes on, handed to it as the app would show it: no
/// device is looked for here, since a test must not meet a person's on the network.
@MainActor
final class PairingTests: XCTestCase {
    private var core: Core!
    private var sent: [LumennaApp.PairEvent] = []

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        sent = []
    }

    /// The Devices page, which pairing's words come with, shown and the app still: a turn of its own
    /// after that would say no pairing is open. Not in `setUp`, whose wait lets no turn through.
    private func devices() {
        core.app.send(.devices(.show))
        waitUntil(still: core.app, { core.app.view.devices != nil }, file: #filePath, line: #line)
    }

    /// Waits up to five seconds for `condition`, the main loop running.
    private func wait(for condition: () -> Bool, _ message: String, file: StaticString = #filePath, line: UInt = #line) {
        let end = Date(timeIntervalSinceNow: 5)
        while !condition(), Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertTrue(condition(), message, file: file, line: line)
    }

    private func view(asking number: UInt32? = nil, waiting: Bool = true, status: String = "Looking.") -> LumennaApp.PairingView {
        LumennaApp.PairingView(
            name: "", theirs: "", mine: nil, running: true, waiting: waiting, finding: true,
            words: number.map { ["a", "b", "\($0)"] }, number: number ?? 0, problem: nil, goingOn: nil, mineLine: nil,
            matching: number.map { "The same words: \($0)" }, status: status, question: nil
        )
    }

    private func pairing() -> PairingModel {
        devices()
        return PairingModel(core: core, thisDevice: "this iPhone", name: "Test iPhone") { [unowned self] in sent.append($0) }
    }

    func testAQuestionAboutTheWordsIsAskedOnceForItsNumberAndAnsweredWithIt() {
        let model = pairing()
        var put: [UInt32] = []
        model.put = { put.append($0.number) }
        model.follow(view(asking: 7))
        model.follow(view(asking: 7))
        XCTAssertEqual(put, [7])
        model.answer(7, matched: true)
        XCTAssertEqual(sent, [.answer(number: 7, matched: true)])
        model.follow(view(asking: 7))
        XCTAssertEqual(put, [7], "a turn from before the answer asks nothing again")
        model.follow(view(asking: 8))
        XCTAssertEqual(put, [7, 8], "the same words are a new question by a new number")
    }

    func testAQuestionTakenBackClosesAnsweringNothingAndTheNextWaitsUntilItHasGone() {
        let model = pairing()
        var put: [UInt32] = []
        var gone: (() -> Void)?
        model.put = { put.append($0.number) }
        model.takeDown = { gone = $0 }
        model.follow(view(asking: 1))
        model.follow(view(status: "The other device said no. Still looking."))
        XCTAssertNotNil(gone, "it is taken down")
        model.follow(view(asking: 2))
        XCTAssertEqual(put, [1], "nothing goes up while one is going")
        model.answer(1, matched: true)
        XCTAssertEqual(sent, [], "a press as it goes answers nothing")
        gone?()
        XCTAssertEqual(put, [1, 2])
        model.answer(1, matched: true)
        XCTAssertEqual(sent, [], "nor does the old one answer the new")
        model.answer(2, matched: false)
        XCTAssertEqual(sent, [.answer(number: 2, matched: false)])
    }

    func testWhyAQuestionClosedIsSaidOnceItHasGoneAndTheStatusSaysIt() {
        let model = pairing()
        var gone: (() -> Void)?
        model.takeDown = { gone = $0 }
        model.follow(view(asking: 1))
        let before = model.newsworthy
        model.follow(view(status: "The other device said no. Still looking."))
        var said: [String] = []
        let shown = NotificationCenter.default.addObserver(forName: Said.posted, object: nil, queue: nil) { said.append(Said.text(of: $0) ?? "") }
        defer { NotificationCenter.default.removeObserver(shown) }
        Announcer.say("The other device said no.")
        XCTAssertEqual(said, [], "it would be cut off by the closing")
        XCTAssertEqual(model.newsworthy, before)
        gone?()
        XCTAssertEqual(model.newsworthy, before + 1, "VoiceOver goes to the status")
        XCTAssertEqual(model.status, "The other device said no. Still looking.")
        wait(for: { said == ["The other device said no."] }, "then it is said")
    }

    func testAWayToPairIsChosenOnlyWhileTheAppMayGoOverToIt() {
        let model = pairing()
        XCTAssertTrue(model.open)
        model.follow(view())
        XCTAssertTrue(model.open, "while it looks, a code may be entered instead")
        model.follow(view(asking: 1, waiting: false))
        XCTAssertFalse(model.open)
        XCTAssertNotNil(model.words.find, "looking on this network is offered")
        model.find()
        XCTAssertEqual(sent, [.find])
    }

    /// The iPhone's screen in a window of its own, UIKit's alerts really shown.
    private func screen() -> (PairingViewController, UINavigationController, UIWindow) {
        devices()
        let screen = PairingViewController(core: core) { [unowned self] in sent.append($0) }
        let bar = UINavigationController(rootViewController: UIViewController())
        let window = UIWindow(windowScene: UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first!)
        window.rootViewController = bar
        window.makeKeyAndVisible()
        bar.pushViewController(screen, animated: false)
        wait(for: { screen.viewIfLoaded?.window != nil && sent.contains { if case .open = $0 { true } else { false } } }, "never shown")
        sent = []
        return (screen, bar, window)
    }

    func testAnAlertClosingAsTheNextComesLosesNeitherAndNoIsTheAnswerReturnGives() throws {
        let (screen, _, window) = screen()
        defer { window.isHidden = true }
        func alert() -> UIAlertController? { screen.presentedViewController as? UIAlertController }
        // Over the alert that asks for a code, which the question takes the place of.
        screen.showFailure("Type or paste the code.")
        screen.model.follow(view(asking: 1))
        wait(for: { alert()?.message == "The same words: 1" }, "the first question never came")
        let first = try XCTUnwrap(alert())
        XCTAssertEqual(first.preferredAction?.title, screen.model.words.matchNo)
        // Taken back while it is still coming up, and the next in the same moment.
        screen.model.follow(view())
        screen.model.follow(view(asking: 2))
        wait(for: { alert()?.message == "The same words: 2" }, "the second question was lost")
        XCTAssertEqual(sent, [], "neither yes nor no")
        wait(for: { alert()?.isBeingPresented == false }, "still coming up")
        screen.model.follow(view())
        wait(for: { screen.presentedViewController == nil }, "it closes by itself")
        XCTAssertEqual(sent, [])
    }

    func testLeavingThePairingScreenByAnyWayGivesItUp() {
        let (_, bar, window) = screen()
        defer { window.isHidden = true }
        bar.setViewControllers([UIViewController()], animated: false)
        wait(for: { sent.contains(.cancel) }, "taken away with its list")
        let (_, tabbed, other) = screen()
        defer { other.isHidden = true }
        let tabs = UITabBarController()
        other.rootViewController = tabs
        tabs.viewControllers = [tabbed, UIViewController()]
        wait(for: { tabbed.topViewController?.viewIfLoaded?.window != nil }, "shown in its tab")
        sent = []
        tabs.selectedIndex = 1
        wait(for: { sent.contains(.cancel) }, "another tab chosen")
        sent = []
        tabs.selectedIndex = 0
        wait(for: { sent.contains { if case .open = $0 { true } else { false } } }, "and come back to, it can pair again")
    }
}
