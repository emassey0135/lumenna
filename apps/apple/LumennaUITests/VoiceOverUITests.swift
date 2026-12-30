import XCTest

/// What VoiceOver itself says, with VoiceOver on: iOS 27's `XCUIVoiceOverService` moves it
/// and hands back its speech, so these check the screen reader's own output, not only the
/// accessibility tree. Actions go through the keyboard commands, which act on VoiceOver's
/// row: no swipe, so nothing here depends on a gesture landing.
@available(iOS 27, *)
@MainActor
final class VoiceOverUITests: XCTestCase {
    private var app: XCUIApplication!
    private var voiceOver: XCUIVoiceOverService { XCUIDevice.shared.voiceOverService }

    override func setUp() async throws {
        // `@available` keeps no test from being run on an older one.
        guard #available(iOS 27, *) else { throw XCTSkip("no VoiceOver service to ask") }
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchEnvironment["LUMENNA_TEST_PROFILE"] = UUID().uuidString
        // Nothing left animating for XCUITest to wait on (`AppDelegate`).
        app.launchEnvironment["LUMENNA_NO_ANIMATIONS"] = "1"
        app.launch()
    }

    override func tearDown() async throws {
        if #available(iOS 27, *) { try? voiceOver.disable() }
    }

    /// Adds tasks through quick add, before VoiceOver is on.
    private func add(_ texts: String...) {
        let tasks = app.tabBars.buttons["Tasks"]
        if tasks.exists { tasks.tap() } else { app.typeKey("2", modifierFlags: .command) }
        for text in texts {
            app.buttons["New Task"].tap()
            let field = app.textViews["Task"]
            XCTAssertTrue(field.waitForExistence(timeout: 5))
            field.typeText(text)
            app.buttons["Add"].tap()
            // It closes once the app has taken the line, before the next is asked for.
            XCTAssertTrue(field.waitForNonExistence(timeout: 5), "quick add closes once the task is added")
        }
    }

    /// Moves VoiceOver forward until it says `words`, and returns what it said.
    @discardableResult
    private func move(to words: String, within steps: Int = 20) throws -> String {
        var said = try voiceOver.currentSpeech().utterance
        for _ in 0..<steps {
            guard !said.contains(words) else { break }
            said = try voiceOver.moveForward().utterance
        }
        XCTAssertTrue(said.contains(words), "VoiceOver never reached \"\(words)\"; it last said \"\(said)\"")
        return said
    }

    func testATaskIsReadAsItsTitleThenWhatIsDueThenThatItHasActions() throws {
        add("call the bank tomorrow")
        try voiceOver.enable()
        let said = try move(to: "call the bank")
        XCTAssertTrue(said.contains("due"), said)
        XCTAssertTrue(said.contains("Actions"), "its swipe actions are offered to VoiceOver: \(said)")
    }

    func testMarkingATaskDoneLeavesVoiceOverOnTheTaskNowInItsPlace() throws {
        add("call the bank", "water the plants")
        try voiceOver.enable()
        try move(to: "call the bank")
        // ⌘K acts on VoiceOver's row, which reaches the app a little after the service hands
        // back the speech: a key pressed before then finds no row in hand and does nothing
        // (on the SE, and on a slow runner's iPhone). So press until the row has gone, which
        // is what the key does; a press that found nothing changed nothing, so pressing again
        // completes only the one row.
        let completed = app.row("call the bank")
        for _ in 0..<5 {
            app.typeKey("k", modifierFlags: .command)
            if completed.waitForNonExistence(timeout: 2) { break }
        }
        XCTAssertFalse(completed.exists, "⌘K marked VoiceOver's row done")
        // Everything said meanwhile: the row focus lands on, then the core's announcement.
        var heard: [String] = []
        let landed = waitUntil {
            let said = (try? self.voiceOver.currentSpeech().utterance) ?? ""
            if heard.last != said { heard.append(said) }
            return said.contains("water the plants")
        }
        let now = (try? voiceOver.currentSpeech().utterance) ?? ""
        XCTAssertTrue(landed, "VoiceOver stays on the row now in the completed one's place; it said \(heard), now \(now)")
    }

    func testThePairingCodeFieldIsFollowedByAPasteButton() throws {
        let settings = app.tabBars.buttons["Settings"]
        if settings.exists {
            settings.tap()
        } else {
            // The iPad's sidebar, shown first where it starts hidden. Not ⌘,: on the 11-inch
            // iPad in portrait the first ⌘, after launch went to the system's Settings app.
            let place = app.row("Settings")
            if !(place.waitForExistence(timeout: 2) && place.isHittable) { app.buttons["Show Sidebar"].firstMatch.tap() }
            place.tap()
        }
        let devices = app.cells.containing(NSPredicate(format: "label CONTAINS 'Devices and Sync'")).firstMatch
        XCTAssertTrue(devices.waitForExistence(timeout: 5), app.debugDescription)
        devices.tap()
        let pair = app.buttons["Pair a Device"]
        XCTAssertTrue(pair.waitForExistence(timeout: 10))
        pair.tap()
        XCTAssertTrue(app.field("Code from the other device").waitForExistence(timeout: 5))
        try voiceOver.enable()
        try move(to: "Code from the other device")
        let said = try voiceOver.moveForward().utterance
        XCTAssertTrue(said.contains("Paste"), "after the field VoiceOver said \"\(said)\"")
        XCTAssertTrue(said.contains("Button"), said)
    }

    /// The line, then its picker. SwiftUI's picker reached VoiceOver unnamed, its title a separate
    /// stop before it.
    func testTheBlockFormsStartIsReadAsStartsAt() throws {
        let today = app.tabBars.buttons["Today"]
        if today.exists { today.tap() } else { app.typeKey("1", modifierFlags: .command) }
        app.buttons["New Block"].tap()
        XCTAssertTrue(app.field("Name").waitForExistence(timeout: 5))
        try voiceOver.enable()
        var heard: [String] = []
        var said = try voiceOver.currentSpeech().utterance
        for _ in 0..<12 {
            guard !said.contains("Lasts") else { break }
            heard.append(said)
            said = try voiceOver.moveForward().utterance
        }
        let start = heard.first { $0.contains("PM") || $0.contains("AM") }
        XCTAssertNotNil(start, "no time was read: \(heard)")
        XCTAssertTrue(start?.hasPrefix("Choose a Time") == true, "the time picker is read as \"\(start ?? "")\"; heard \(heard)")
        let line = heard.firstIndex { $0.hasPrefix("Starts at") }
        XCTAssertNotNil(line, "the line it fills: \(heard)")
        XCTAssertEqual(line.map { $0 + 1 }, heard.firstIndex { $0.hasPrefix("Choose a Time") }, "the picker is next after it: \(heard)")
        XCTAssertEqual(heard.filter { $0.hasPrefix("Starts at") }.count, 1, "said more than once: \(heard)")
    }

    func testTheDayIsReadAsAHeadingThenItsButtons() throws {
        try voiceOver.enable()
        try move(to: "Heading")
        try move(to: "New Block Button")
        try move(to: "Previous Day Button")
        try move(to: "Go to Day Button")
    }


    /// Every action VoiceOver offers on the row it is on, in its order and as often as it lists
    /// each: one whole round of its actions rotor (VO-Command-Down Arrow). Stopping at the first
    /// name heard again cannot see a repeat, since a doubled action ends the walk with every
    /// count at 1, so this steps far enough to come round more than twice and takes the shortest
    /// run that the walk repeats.
    private func actionsOffered() -> [String] {
        var heard: [String] = []
        for _ in 0..<64 {
            app.typeKey(.downArrow, modifierFlags: [.control, .option, .command])
            heard.append(waitForSpeech(after: heard.last))
        }
        // The first presses can go unheard as VoiceOver takes up the rotor, and the system may say
        // something of its own over a name ("Keyboard visible"), so the round is looked for in any
        // stretch of the walk long enough that a name said twice cannot pass for one.
        let stretch = 28
        for length in 1...(stretch / 2) {
            for start in 0...(heard.count - stretch) {
                let walk = heard[start..<(start + stretch)]
                if walk.indices.dropFirst(length).allSatisfy({ walk[$0] == walk[$0 - length] }) {
                    return Array(walk.prefix(length))
                }
            }
        }
        XCTFail("the actions rotor never came round: \(heard)")
        return []
    }

    /// What VoiceOver says once it says something other than `previous`.
    private func waitForSpeech(after previous: String?) -> String {
        var said = ""
        _ = waitUntil {
            said = (try? self.voiceOver.currentSpeech().utterance) ?? ""
            return !said.isEmpty && said != previous
        }
        return said
    }

    func testATaskOffersVoiceOverEachOfItsActionsOnceTheSwipedOnesAmongThem() throws {
        add("call the bank tomorrow")
        try voiceOver.enable()
        try move(to: "call the bank")
        let offered = actionsOffered()
        // Reminders too: a task with a due date has something for a reminder to count from.
        let actions = ["Mark Done", "Edit Details", "Put in a Block", "Move to Project", "Make Subtask Of", "Wait For", "Energy", "Reminders", "Duplicate", "Save as Template", "Move to Trash"]
        for action in actions {
            XCTAssertEqual(offered.filter { $0 == action }.count, 1, "\(action) once among \(offered)")
        }
        print("VoiceOver offers a task: \(offered)")
        let others = offered.filter { !actions.contains($0) }
        XCTAssertTrue(others.allSatisfy { $0.localizedCaseInsensitiveContains("activate") || $0.localizedCaseInsensitiveContains("context menu") },
                      "nothing else but VoiceOver's own: \(offered)")
    }

    func testABlockOffersVoiceOverEachOfItsActionsOnceItsMenuOnlyActionsAmongThem() throws {
        add("call the bank")
        let today = app.tabBars.buttons["Today"]
        if today.exists { today.tap() } else { app.typeKey("1", modifierFlags: .command) }
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Deep work")
        let repeats = app.field("Repeats")
        repeats.scrolledTo(in: app).tap()
        repeats.typeText("every day")
        // A new block's form adds, under the app's Add.
        app.buttons["Add"].tap()
        // A sitting under it, through the long-press menu, so that it offers Collapse too.
        let block = app.cells.containing(NSPredicate(format: "label CONTAINS 'Deep work'")).firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5))
        block.press(forDuration: 1.2)
        app.buttons["Assign a Task"].firstMatch.tap()
        app.row("call the bank").tap()
        XCTAssertTrue(app.alerts["Planned Length"].waitForExistence(timeout: 5))
        app.alerts.buttons["Save"].tap()
        XCTAssertTrue(app.row("call the bank").waitForExistence(timeout: 5))
        try voiceOver.enable()
        try move(to: "Deep work", within: 30)
        let offered = actionsOffered()
        print("VoiceOver offers a block: \(offered)")
        for action in ["Assign a Task", "Edit Block", "Cancel This Day", "Reminders", "Delete Block", "Collapse"] {
            XCTAssertEqual(offered.filter { $0 == action }.count, 1, "\(action) once among \(offered)")
        }
    }

    /// Whether `condition` comes true within five seconds, asked four times a second.
    /// Turns VoiceOver's rotor (VO-Command-Right Arrow) until it says `name`.
    private func chooseRotor(_ name: String) {
        var heard: [String] = []
        for _ in 0..<20 {
            app.typeKey(.rightArrow, modifierFlags: [.control, .option, .command])
            let said = waitForSpeech(after: heard.last)
            heard.append(said)
            if said.contains(name) { return }
        }
        XCTFail("the rotor never offered \(name): \(heard)")
    }

    /// Steps the rotor chosen (VO-Command-Down or Up Arrow) and returns what VoiceOver says.
    private func stepRotor(forward: Bool, after previous: String) -> String {
        app.typeKey(forward ? .downArrow : .upArrow, modifierFlags: [.control, .option, .command])
        return waitForSpeech(after: previous)
    }

    func testTheOverdueRotorGoesBackToTheOverdueTaskPastTheOthers() throws {
        add("pay the rent yesterday", "call the bank tomorrow", "water the plants")
        try voiceOver.enable()
        try move(to: "water the plants")
        chooseRotor("Overdue")
        let said = stepRotor(forward: false, after: "Overdue")
        XCTAssertTrue(said.contains("pay the rent"), "the Overdue rotor said \"\(said)\"")
    }

    func testTheBlocksRotorStepsFromOneBlockToTheNextPastTheFreeTime() throws {
        // Blocks through quick add's own `block` lines, later today, with time free between.
        add("block Morning 6am-7am", "block Evening 9pm-10pm")
        let today = app.tabBars.buttons["Today"]
        if today.exists { today.tap() } else { app.typeKey("1", modifierFlags: .command) }
        try voiceOver.enable()
        try move(to: "Morning")
        chooseRotor("Blocks")
        let next = stepRotor(forward: true, after: "Blocks")
        XCTAssertTrue(next.contains("Evening"), "the Blocks rotor said \"\(next)\"")
    }

    private func waitUntil(_ condition: () -> Bool) -> Bool {
        for _ in 0..<20 {
            if condition() { return true }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.25))
        }
        return condition()
    }
}
