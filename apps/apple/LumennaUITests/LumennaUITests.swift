import UIKit
import XCTest

/// The app driven the way a VoiceOver user drives it: by accessibility label, not by position.
final class LumennaUITests: XCTestCase {
    private var app: XCUIApplication!

    /// The iPhone's Browse tab's tests: the iPad has no Browse, its sidebar making projects,
    /// labels and filters (SidebarUITests). Skipped before the app launches, since launching it
    /// and going to Tasks took a slow iPad runner most of a test's three minutes.
    private static let browseOnly: Set<String> = [
        "testATasksProjectIsChosenFromTheProjects",
        "testAProjectHoldsTheTasksAddedInIt",
        "testABrowseRowSaysItsNameOnceAndItsCountOnce",
        "testLabelsAndSavedFiltersCanBeMade",
        "testUndoIsOfferedOnBrowseScreensToo",
    ]

    override func setUpWithError() throws {
        // "-[LumennaUITests.LumennaUITests testName]"
        let test = name.split(separator: " ").last.map { String($0.dropLast()) } ?? name
        try XCTSkipIf(pad && Self.browseOnly.contains(test), "the iPad makes projects, labels and filters from its sidebar (SidebarUITests)")
        continueAfterFailure = false
        app = XCUIApplication()
        // A fresh store for every test, in the app's temporary directory.
        app.launchEnvironment["LUMENNA_TEST_PROFILE"] = UUID().uuidString
        // Nothing left animating for XCUITest to wait on (`AppDelegate`).
        app.launchEnvironment["LUMENNA_NO_ANIMATIONS"] = "1"
        app.launch()
        // The app opens on the day; most of these tests are about tasks.
        tab("Tasks")
    }


    /// The screen as it was when a check failed, kept with the results: what went wrong on a
    /// runner can be seen, not only read about.
    override func record(_ issue: XCTIssue) {
        // The screen's, not the app's: an app that has ended has none, and failing to take it came here again.
        if app != nil {
            let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            shot.name = "Failure"
            shot.lifetime = .keepAlways
            add(shot)
        }
        super.record(issue)
    }

    private var pad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// A tab on iPhone; on iPad, the sidebar's place of that name. Browse is the iPhone's way
    /// to projects, labels, filters, blocks and the trash, which the iPad's sidebar lists
    /// itself, so there it is nowhere to go (`browse`).
    private func tab(_ name: String) {
        if !pad {
            app.tabBars.buttons[name].tap()
            return
        }
        if name == "Browse" {
            // The sidebar is what lists projects, blocks and the trash: shown, so the test's
            // next tap finds them there.
            let shown = app.buttons["Hide Sidebar"].firstMatch
            if !(shown.exists && shown.isHittable) { app.buttons["Show Sidebar"].firstMatch.tap() }
            return
        }
        // A hidden sidebar's rows still exist, off the screen: only one that can be tapped will do.
        let place = app.row(name)
        if !(place.waitForExistence(timeout: 2) && place.isHittable) { app.buttons["Show Sidebar"].firstMatch.tap() }
        // At a large text size the sidebar runs past the screen: Settings, its last row, is below.
        let sidebar = app.coordinate(withNormalizedOffset: CGVector(dx: 0.12, dy: 0.7))
        for _ in 0..<6 {
            guard !place.isHittable else { break }
            sidebar.press(forDuration: 0.05, thenDragTo: sidebar.withOffset(CGVector(dx: 0, dy: -300)))
        }
        place.tap()
    }

    /// Answers a one-line prompt.
    private func answer(_ text: String, with button: String) {
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(text)
        app.alerts.buttons[button].tap()
    }

    /// Answers a question in the filter language: a sheet, not an alert, since its line completes.
    private func answerQuery(_ text: String) {
        let field = app.textViews["Query"]
        XCTAssertTrue(field.waitForExistence(timeout: 5), app.debugDescription)
        field.typeText(text)
        app.navigationBars.buttons["Add"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 5))
    }

    private func cell(containing text: String) -> XCUIElement {
        app.cells.containing(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    /// Opens what the cell stands for, once it is there: a slow machine draws a tab's list after the tab,
    /// and a small phone keeps the last of its places below the screen.
    private func open(_ text: String) {
        XCTAssertTrue(app.cells.firstMatch.waitForExistence(timeout: 15), "no list to find \(text) in")
        let cell = cell(containing: text)
        if !cell.waitForExistence(timeout: 5) || !cell.isHittable { _ = reveal(text) }
        XCTAssertTrue(cell.waitForExistence(timeout: 5), "no row says \(text)")
        cell.tap()
    }

    /// A cell, scrolled to first: a list makes no cell for a row off the screen, which on a
    /// small phone at a large text size is most of them.
    private func reveal(_ text: String) -> XCUIElement {
        let found = cell(containing: text)
        // Down the list first, then back up for a row above. On iPad over the list's column:
        // the middle of the screen is the page open beside it.
        let list = pad ? app.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.6)) : nil
        for step in 0..<14 {
            guard !found.exists || !found.isHittable else { break }
            if let list {
                list.press(forDuration: 0.05, thenDragTo: list.withOffset(CGVector(dx: 0, dy: step < 6 ? -300 : 300)))
            } else if step < 6 { app.swipeUp() } else { app.swipeDown() }
        }
        return found
    }

    /// Shows a row's swipe actions, as VoiceOver lists them.
    private func reveal(actionsOf row: XCUIElement, leading: Bool = false) {
        // Clear of the tab bar first, which takes the swipe of a row under it: on a small phone the day's last is.
        let bar = app.tabBars.firstMatch
        if !pad, bar.exists, row.frame.maxY > bar.frame.minY { app.swipeUp() }
        if leading { row.swipeRight() } else { row.swipeLeft() }
    }

    /// Swipes `row` and presses `action`: again where the first swipe came while the list was still moving,
    /// which on a slow machine shows nothing.
    private func press(_ action: String, onSwiped row: XCUIElement) {
        let button = app.buttons[action].firstMatch
        for _ in 0..<3 {
            reveal(actionsOf: row)
            if button.waitForExistence(timeout: 3) { break }
        }
        button.tap()
    }

    /// Opens a row's long-press menu, which holds every one of its actions, and chooses one.
    private func choose(_ action: String, fromMenuOf row: XCUIElement) {
        row.press(forDuration: 1.2)
        let item = app.buttons[action].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5), "the menu offers \(action)")
        item.tap()
    }

    /// Presses an alert's button. On iPad the first tap on an alert whose text field has had
    /// nothing typed into it only ends editing, and the button needs a second; the alert going
    /// is what says it was pressed.
    private func press(alertButton name: String) {
        let alert = app.alerts.firstMatch
        for _ in 0..<2 {
            guard alert.exists else { break }
            alert.buttons[name].tap()
            _ = alert.waitForNonExistence(timeout: 1)
        }
    }

    /// Back to the list a page was opened from. On iPad the list is still beside the page,
    /// and the first bar button there is the sidebar's.
    private func goBack() {
        if !pad { app.navigationBars.buttons.element(boundBy: 0).tap() }
    }

    private func add(_ text: String) {
        app.buttons["New Task"].tap()
        let field = app.textViews["Task"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(text)
        app.buttons["Add"].tap()
        // Closed, its dimming gone, before anything is judged: an audit just after found the
        // list's text under contrast as the dimming faded.
        XCTAssertTrue(field.waitForNonExistence(timeout: 5), "quick add closes once the task is added")
    }

    private func row(_ title: String) -> XCUIElement { app.row(title) }

    func testALineQuickAddRefusesStaysToBePutRightAndAddsOnceItIs() {
        app.buttons["New Task"].tap()
        let field = app.textViews["Task"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("call the bank #Wrok")
        app.buttons["Add"].tap()
        // The app's reason, in place of what would have been added.
        let why = app.staticTexts.containing(NSPredicate(format: "label CONTAINS[c] 'Wrok'")).firstMatch
        XCTAssertTrue(why.waitForExistence(timeout: 5))
        XCTAssertFalse(field.waitForNonExistence(timeout: 2), "the sheet stays")
        XCTAssertEqual(field.value as? String, "call the bank #Wrok", "with what was typed")
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 6))
        app.buttons["Add"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 5), "added, it closes")
        XCTAssertTrue(row("call the bank").waitForExistence(timeout: 5))
        // And the next is a line of its own.
        app.buttons["New Task"].tap()
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertNotEqual(field.value as? String, "call the bank")
    }

    /// A widget, a control or the Home Screen's quick action while an alert is up: the app goes to
    /// what was asked for, and its questions still come up after.
    func testALaunchWhileAQuestionIsOpenAsksItsOwnAndTheNextStillComesUp() throws {
        tab("Today")
        app.buttons["Go to Day"].tap()
        let day = app.field("Day")
        XCTAssertTrue(day.waitForExistence(timeout: 5))
        app.open(try XCTUnwrap(URL(string: "lumenna://open/energy-today")))
        let low = app.buttons["Low"].firstMatch
        XCTAssertTrue(low.waitForExistence(timeout: 10), "the launch's own question:\n\(app.debugDescription)")
        XCTAssertFalse(day.exists, "the one it replaced is gone")
        // Still there once everything has settled, not taken down with what it replaced.
        XCTAssertFalse(low.waitForNonExistence(timeout: 2))
        app.buttons["High"].firstMatch.tap()
        XCTAssertTrue(low.waitForNonExistence(timeout: 5))
        app.buttons["Go to Day"].tap()
        XCTAssertTrue(day.waitForExistence(timeout: 5), "and the next question comes up")
    }

    /// The filter field, SwiftUI's.
    private var filterField: XCUIElement { app.field("Filter") }

    func testAddingATaskReadsItBackAndListsIt() {
        app.buttons["New Task"].tap()
        let field = app.textViews["Task"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("write the chapter p1")
        // The readback names what will be saved before anything is.
        let readback = app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'priority 1'"))
        XCTAssertTrue(readback.firstMatch.waitForExistence(timeout: 5))
        app.buttons["Add"].tap()

        XCTAssertTrue(row("write the chapter").waitForExistence(timeout: 5))
    }

    func testTodayMeansTodayWhereThePhoneIs() {
        add("water the plants today")
        // The core works "today" out in the phone's own time zone; in UTC it is already
        // tomorrow every evening in the Americas, and the row would say "due yesterday".
        let cell = row("water the plants")
        XCTAssertTrue(cell.waitForExistence(timeout: 5))
        XCTAssertTrue(
            (cell.value as? String ?? "").contains("due today"),
            "the row says \(cell.value ?? "nothing")"
        )
    }

    func testTheFiltersCompletionsAreAStripAndAListItsButtonOpens() throws {
        add("ring the bank @calls")
        let filter = app.field("Filter")
        XCTAssertTrue(filter.waitForExistence(timeout: 5))
        filter.tap()
        filter.typeText("@ca")
        // The strip above the keyboard, then the list its button opens.
        let show = app.buttons["Show Completions"]
        XCTAssertTrue(show.waitForExistence(timeout: 5), app.debugDescription)
        show.tap()
        let calls = app.buttons["calls, label"]
        XCTAssertTrue(calls.waitForExistence(timeout: 5), app.debugDescription)
        calls.tap()
        let filled = NSPredicate(format: "value BEGINSWITH '@calls'")
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: filled, evaluatedWith: filter)], timeout: 5), .completed, "\(filter.value ?? "")")
        // Return is done with it, and never a line break in it.
        filter.typeText("\n")
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "the keyboard went")
        XCTAssertFalse((filter.value as? String ?? "").contains("\n"), "\(filter.value ?? "")")
    }

    func testCompletingRemovesTheTaskAndUndoBringsItBack() {
        add("review PR")
        let cell = row("review PR")
        XCTAssertTrue(cell.waitForExistence(timeout: 5))

        reveal(actionsOf: cell, leading: true)
        app.buttons["Mark Done"].tap()
        XCTAssertTrue(cell.waitForNonExistence(timeout: 5))

        app.buttons["Undo"].tap()
        if !row("review PR").waitForExistence(timeout: 5) {
            print("UNDOTREE\n\(app.debugDescription)")
            XCTFail("the task did not come back")
        }
    }

    func testATasksLongPressMenuHoldsEveryActionItHasAndRunsThem() {
        add("water the plants")
        let task = row("water the plants")
        XCTAssertTrue(task.waitForExistence(timeout: 5))
        task.press(forDuration: 1.2)
        for action in ["Mark Done", "Edit Details", "Put in a Block", "Move to Project", "Make Subtask Of", "Wait For", "Move to Trash"] {
            XCTAssertTrue(app.buttons[action].firstMatch.waitForExistence(timeout: 5), "the menu offers \(action)")
        }
        app.buttons["Mark Done"].firstMatch.tap()
        XCTAssertTrue(task.waitForNonExistence(timeout: 5), "done from the menu, so no longer listed")
    }

    func testAFilterSaysHowItWasUnderstood() {
        add("urgent thing p1")
        add("other thing")
        let filter = filterField
        filter.tap()
        filter.typeText("p1")
        let readback = app.staticTexts.containing(NSPredicate(format: "label CONTAINS '1 task'"))
        XCTAssertTrue(readback.firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(row("urgent thing").exists)
        XCTAssertFalse(row("other thing").exists)
    }

    func testEditingATaskSavesOnlyWhatChanged() {
        add("draft")
        row("draft").tap()
        // Found by its label, which a SwiftUI text field loses once it has text unless it
        // is given one.
        let title = app.field("Title")
        if !title.waitForExistence(timeout: 5) {
            XCTFail("no Title field in:\n\(app.debugDescription)")
        }
        filled(title, with: "draft")
        replace(title, with: "draft the essay")
        app.buttons["Save"].tap()
        goBack()
        XCTAssertTrue(row("draft the essay").waitForExistence(timeout: 5))
    }

    func testATasksTitleIsOneLineAndReturnSavesIt() {
        add("draft")
        row("draft").tap()
        let title = app.field("Title")
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        filled(title, with: "draft")
        // Return saves rather than starting a second line.
        replace(title, with: "draft the essay\n")
        XCTAssertEqual(title.value as? String, "draft the essay")
        goBack()
        XCTAssertTrue(row("draft the essay").waitForExistence(timeout: 5))
    }

    /// Waits for the form to hold the task's own value. The form takes the app's values once
    /// the app is still (`TaskForm.fill`), a moment after its fields exist on a slow runner: a
    /// double tap on the field still empty selected nothing, the value then came in behind the
    /// cursor, and "draft the essay" was typed in front of it ("draft the essay draft").
    private func filled(_ field: XCUIElement, with value: String) {
        let has = NSPredicate(format: "value == %@", value)
        let filled = expectation(for: has, evaluatedWith: field)
        wait(for: [filled], timeout: 10)
    }

    /// It starts one day and is due another, so it is on both, a row of its own on each.
    func testATaskOnTwoDaysOfUpcomingIsARowOnEach() throws {
        add("essay from tomorrow in 3 days")
        if pad {
            tab("Upcoming")
        } else {
            tab("Browse")
            open("Upcoming")
        }
        let rows = app.buttons.matching(NSPredicate(format: "label == 'essay'"))
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(rows.count, 2, app.debugDescription)
        let (starts, due) = (rows.element(boundBy: 0), rows.element(boundBy: 1))
        XCTAssertLessThan(starts.frame.maxY, due.frame.minY)
        // The second opens the task, and coming back finds both as they were.
        due.tap()
        if !pad { goBack() }
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(rows.count, 2)
        reveal(actionsOf: due, leading: true)
        let done = app.buttons["Mark Done"].firstMatch
        if done.exists { done.tap() }
        XCTAssertTrue(rows.firstMatch.waitForNonExistence(timeout: 5), "done, it is off both days")
    }

    func testATasksProjectIsChosenFromTheProjects() throws {
        tab("Browse")
        open("Projects")
        app.buttons["New Project"].tap()
        answer("Work", with: "Add")
        XCTAssertTrue(cell(containing: "Work").waitForExistence(timeout: 5))
        tab("Tasks")
        add("draft")
        row("draft").tap()
        let project = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Project'")).firstMatch
        XCTAssertTrue(project.waitForExistence(timeout: 5), "no Project in:\n\(app.debugDescription)")
        project.tap()
        // The projects, in a list of their own: the Inbox and Work.
        let work = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Work'")).firstMatch
        XCTAssertTrue(work.waitForExistence(timeout: 5), "no Work in:\n\(app.debugDescription)")
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Inbox'")).firstMatch.exists)
        try audit(.all, "project list")
        work.tap()
        XCTAssertTrue(project.waitForExistence(timeout: 5))
        app.buttons["Save"].tap()
        // Saved: the task's page, opened again, has it in Work.
        goBack()
        row("draft").tap()
        XCTAssertTrue(project.waitForExistence(timeout: 5))
        let said = "\(project.label) \(project.value as? String ?? "")"
        XCTAssertTrue(said.contains("Work"), said)
    }

    /// Whether a scroll view's edge cuts through `frame`, part inside and part outside, or it
    /// lies under a navigation bar or its scroll edge, or a tab bar, which blurs it.
    private func cutByAScrollEdge(_ frame: CGRect) -> Bool {
        let scrolling = app.collectionViews.allElementsBoundByIndex + app.scrollViews.allElementsBoundByIndex
            + app.tables.allElementsBoundByIndex
        let cut = scrolling.contains { view in
            let visible = view.frame.intersection(frame)
            return !visible.isNull && visible.height > 0 && visible.height < frame.height - 1
        }
        // The bar's own frame, and the soft scroll edge beneath it, which blurs and dims what
        // is under it whether scrolled or not: the line at the top of a SwiftUI list failed
        // there on the SE and the iPad and passed on the larger iPhone.
        let underABar = app.navigationBars.allElementsBoundByIndex.contains { bar in
            var edge = bar.frame
            edge.size.height += 24
            let under = edge.intersection(frame)
            return !under.isNull && under.height > 0
        }
        // The tab bar floats over the end of a list, whose text shows through it.
        return cut || underABar || app.tabBars.allElementsBoundByIndex.contains { $0.frame.intersects(frame) }
    }

    /// The first text the edge of the scroll view it is in cuts through, by its label, if any: a row
    /// that is a button is one, its text its label (the block form's kinds). One a sheet's own list
    /// only lies over is not cut.
    private func cutText() -> String? {
        let scrolling = app.collectionViews.allElementsBoundByIndex + app.scrollViews.allElementsBoundByIndex
            + app.tables.allElementsBoundByIndex
        for view in scrolling {
            let edges = view.frame
            let texts = view.staticTexts.allElementsBoundByIndex + view.buttons.allElementsBoundByIndex
            let cut = texts.first { text in
                let visible = edges.intersection(text.frame)
                return !visible.isNull && visible.height > 0 && visible.height < text.frame.height - 1
            }
            if let cut { return cut.label }
        }
        // The tab bar floats over the end of a list, whose text shows through it.
        let bars = app.tabBars.allElementsBoundByIndex.map(\.frame)
        for view in scrolling {
            let texts = view.staticTexts.allElementsBoundByIndex + view.buttons.allElementsBoundByIndex
            if let under = texts.first(where: { text in bars.contains { $0.intersects(text.frame) } }) { return under.label }
        }
        return nil
    }

    /// Runs the audit and fails once with every issue it found, each with the element it
    /// objects to. Left to itself the audit stops at the first, which hides the rest.
    /// `namedRows` is for forms built from `NamedRow` or `NamedDatePicker`, whose visible field names are hidden
    /// from VoiceOver on purpose — the field carries the name — and which the audit reports
    /// as possibly inaccessible text. Only that finding, only on those screens.
    /// `overADay` is for a sheet the iPad shows over the drawn day.
    private func audit(
        _ types: XCUIAccessibilityAuditType = .all, _ screen: String = "", namedRows: Bool = false, overADay: Bool = false
    ) throws {
        var issues: [String] = []
        // Once SwiftUI's fades have finished: a task's title just added, in the full text
        // colour, failed contrast as it faded in, on the SE here and on CI's slower iPhone a
        // second later still. So a contrast finding is looked at again, two seconds on and then
        // five, since three simulators at once are slower yet (the iPad's block form): a fade
        // under way is not what anyone reads, and text that fails at rest fails every look.
        var lookAgain = true
        for wait in [1.0, 2.0, 5.0] {
            guard lookAgain else { break }
            issues = []
            lookAgain = false
            Thread.sleep(forTimeInterval: wait)
            try app.performAccessibilityAudit(for: types) { issue in
                // The keyboard's predictive-text cells are the system's, not this app's, and
                // nothing here can label them.
                if issue.detailedDescription.contains("TUIPredictionViewCell") {
                    return true
                }
                // Text a scrolling form's edge cuts through, half drawn, or scrolled under the bar:
                // the audit measures it against whatever lies outside the form — on iPad the dimmed
                // page around a sheet — or the bar's blur. Only contrast, only an element cut that
                // way: the same text shown whole is judged elsewhere (the settings pages' captions).
                if issue.auditType == .contrast, let element = issue.element, self.cutByAScrollEdge(element.frame) {
                    return true
                }
                // The same, where the audit cannot say which element it judged: a text the screen's
                // own edge cuts is reported with none. The task form's Energy caption, cut by the
                // iPad's bottom edge, failed so on every run. Only contrast with no element, and
                // only while some text is cut that way.
                if issue.auditType == .contrast, issue.element == nil, let cut = self.cutText() {
                    print("AUDIT \(screen): contrast with no element, beside text cut by an edge: \(cut)")
                    return true
                }
                if issue.judgesAPadRowNotItsText { return true }
                if issue.clipsABarsOwnTitle(in: self.app) { return true }
                if issue.readsTheDrawing(in: self.app, behind: overADay) { return true }
                // SwiftUI text is reported as only *partly* scaling — captions, and once even a
                // stock button — though `testSettingsPagesAtTheLargestTextSize` keeps screenshots
                // of every form page at the largest size showing it at full size. Only that
                // variant, only on SwiftUI's nodes: "unsupported" outright, or on a UIKit element,
                // still fails.
                if namedRows, issue.compactDescription == "Potentially inaccessible text" {
                    return true
                }
                if issue.auditType == .dynamicType,
                   issue.compactDescription.contains("partially"),
                   issue.detailedDescription.contains("SwiftUI") {
                    return true
                }
                // The same finding against a `NamedRow`'s hidden name, which the audit sees drawn
                // but cannot resolve to an element: reported with no element, so its description
                // names no SwiftUI node, beside the "Potentially inaccessible text" above, and only
                // in some runs (the Planning page on iPad passed at 69fbcb7 and failed at the same
                // commit an hour later). Only on those screens, only with no element. On the small
                // iPhone the Planning page, whose urgency weights wrap over three lines under
                // their hidden name, has it reported as unsupported outright, every run, though the
                // largest-size screenshots show the page scaling whole.
                if namedRows, issue.element == nil, issue.auditType == .dynamicType {
                    return true
                }
                let element = issue.element.map { "\($0.elementType.rawValue) '\($0.label)' \($0.frame)" }
                let finding = "\(issue.compactDescription) — \(issue.detailedDescription) [\(element ?? "unnamed element")]"
                print("AUDIT \(screen): \(finding)")
                // An older iOS' auditor finds text clipped it cannot name, and judges contrast through
                // a bar's blur, on screens the newest passes: printed, and the newest decides.
                guard #available(iOS 26, *) else { return true }
                issues.append(finding)
                // A contrast finding on the first look is looked at again before anything
                // fails: CI's AUDIT_ATTACH failed the test on it at once.
                if issue.auditType == .contrast, wait < 5.0 {
                    lookAgain = true
                    return true
                }
                // With AUDIT_ATTACH the audit fails the test itself, attaching what it found,
                // before the assertion below can say which element it was.
                return ProcessInfo.processInfo.environment["AUDIT_ATTACH"] == nil
            }
        }
        XCTAssertTrue(issues.isEmpty, "\(screen)\n" + issues.joined(separator: "\n"))
    }

    func testTheTaskListPassesAnAccessibilityAudit() throws {
        add("write the chapter tomorrow p1")
        XCTAssertTrue(row("write the chapter").waitForExistence(timeout: 5))
        try audit()
    }

    func testQuickAddPassesAnAccessibilityAudit() throws {
        app.buttons["New Task"].tap()
        XCTAssertTrue(app.textViews["Task"].waitForExistence(timeout: 5))
        app.textViews["Task"].typeText("call mum friday")
        // The iPad keyboard's suggestion bar is the system's, and the audit finds unnamed text
        // in it; the iPhone's is excused by name (TUIPredictionViewCell). Hidden, the sheet
        // is what is judged.
        if pad {
            let hide = app.keyboards.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'keyboard'")).firstMatch
            if hide.exists { hide.tap() }
        }
        try audit()
    }

    // MARK: - The day

    func testGoToDayTakesATypedDayAndSaysOneItCannotRead() throws {
        tab("Today")
        app.buttons["Go to Day"].tap()
        let field = app.field("Day")
        XCTAssertTrue(field.waitForExistence(timeout: 5), "no Day field in:\n\(app.debugDescription)")
        // Contrast and touch targets only: the system's own inline calendar fails the Dynamic
        // Type and text checks by itself, its day numbers fixed in size.
        try audit([.contrast, .hitRegion], "go to day")
        field.tap()
        field.typeText("someday soon\n")
        // Not a day: the sheet stays, saying why.
        XCTAssertTrue(field.exists)
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS[c] 'someday soon'")).firstMatch.waitForExistence(timeout: 5))
        // Twenty days off, so the title is the date itself, not "Tomorrow" or a weekday,
        // whatever day the test runs.
        let ahead = Calendar.current.date(byAdding: .day, value: 20, to: Date())!
        let day = Calendar.current.component(.day, from: ahead)
        let month = DateFormatter().monthSymbols[Calendar.current.component(.month, from: ahead) - 1]
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 20) + "\(day) \(month)\n")
        XCTAssertTrue(app.navigationBars.matching(NSPredicate(format: "identifier CONTAINS %@ OR identifier CONTAINS %@", "\(day) \(month)", "\(month) \(day)")).firstMatch.waitForExistence(timeout: 5),
                      "the day typed, shown:\n\(app.debugDescription)")
    }

    /// The start a new block today opens at: the next whole hour, never before the day starts
    /// (8 AM in a new store) and never past 11 PM, as its line has it.
    private func nextHour(after now: Date) -> String {
        let hour = max(8, min(Calendar.current.component(.hour, from: now) + 1, 23))
        return String(format: "%02d:00", hour)
    }

    func testANewBlockStartsAtTheNextHour() {
        tab("Today")
        let before = Date.now
        app.buttons["New Block"].tap()
        let start = app.field("Starts at")
        XCTAssertTrue(start.waitForExistence(timeout: 5))
        let shown = start.value as? String ?? ""
        // Either side of the hour, should it turn while the form opens.
        XCTAssertTrue([nextHour(after: before), nextHour(after: .now)].contains(shown), "starts at \(shown)")
    }

    /// A day and a time are each typed in a line, or chosen in the picker beside it, which shows
    /// what the line says and fills it.
    func testABlocksDayAndStartAreTypedOrChosenAndTheLineAndItsPickerAgree() {
        tab("Today")
        app.buttons["New Block"].tap()
        // Down the form, since on a small iPhone the fields above are scrolled out of reach.
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Deep work\n")
        replace(app.field("Day"), with: "tomorrow")
        let start = app.field("Starts at")
        replace(start, with: "9:30pm")
        let chosen = app.datePickers["Choose a Time"].firstMatch.descendants(matching: .any).firstMatch
        XCTAssertTrue(chosen.waitForValue("9:30\u{202F}PM"), "the picker shows it: \(chosen.value ?? "")")
        setStart((hour: "3", minute: "00", period: "PM"))
        XCTAssertTrue(start.waitForValue("15:00"), "and fills it")
        app.buttons["Add"].tap()
        XCTAssertTrue(name.waitForNonExistence(timeout: 5))
        app.buttons["Next Day"].tap()
        XCTAssertTrue(cell(containing: "Deep work").waitForExistence(timeout: 5), "on the day typed")
    }

    /// The day to scale is over the list, or beside it on an iPad: out of the accessibility tree, so
    /// it is pressed by where it is. A day that is not today opens an hour before its first block.
    func testABlockDraggedInTheDrawnDayIsMovedAndPressedThereIsOpened() {
        tab("Today")
        app.buttons["Next Day"].tap()
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Deep work\n")
        replace(app.field("Starts at"), with: "9:00")
        app.buttons["Add"].tap()
        XCTAssertTrue(name.waitForNonExistence(timeout: 5))
        let block = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Deep work' AND label CONTAINS '9:00'")).firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5), app.debugDescription)
        let bar = app.navigationBars.firstMatch.frame
        let window = app.windows.firstMatch.frame
        // Beside the list, whose first line is then at the top, or over it in its own column.
        let over = app.buttons["Next Day"].frame.minY - bar.maxY > window.height * 0.3
        let x = over ? block.frame.midX : (block.frame.maxX + window.maxX) / 2
        // Four lines of text to the hour, a line 17 points at the ordinary size.
        let at = { (hours: CGFloat) in self.app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: bar.maxY + hours * 68)) }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Drawn day"
        shot.lifetime = .keepAlways
        add(shot)
        // Just made, it is in hand, so a finger drags it, and a press opens it.
        at(1.3).press(forDuration: 0.1, thenDragTo: at(2.3))
        let moved = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Deep work' AND label BEGINSWITH '10:0'")).firstMatch
        XCTAssertTrue(moved.waitForExistence(timeout: 5), app.debugDescription)
        at(2.5).tap()
        XCTAssertTrue(app.navigationBars["Change Deep work"].waitForExistence(timeout: 5), app.debugDescription)
    }

    func testAnotherDayAsksTheStartAgainUntilTheStartIsSet() {
        tab("Today")
        app.buttons["New Block"].tap()
        let day = app.datePickers["Choose a Day"].firstMatch
        XCTAssertTrue(day.waitForExistence(timeout: 5))
        let start = app.field("Starts at")
        func shown() -> String { start.value as? String ?? "" }
        // Another day of this month, so the calendar shows it without paging: the 1st, or the
        // 2nd when today is the 1st.
        let calendar = Calendar.current
        var parts = calendar.dateComponents([.year, .month, .day], from: .now)
        parts.day = parts.day == 1 ? 2 : 1
        let other = calendar.date(from: parts) ?? .now
        // The control in its row: iOS 17 takes no tap beside it.
        (day.buttons.firstMatch.exists ? day.buttons.firstMatch : day).tap()
        let choice = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", other.formatted(.dateTime.month(.wide).day()))).firstMatch
        XCTAssertTrue(choice.waitForExistence(timeout: 5), app.debugDescription)
        choice.tap()
        app.navigationBars["New Block"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(choice.waitForNonExistence(timeout: 5), "the calendar stayed open")
        // Another day starts when the day starts: 8 AM in a new store.
        XCTAssertEqual(app.field("Day").value as? String, other.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day()), "the line the calendar fills")
        XCTAssertEqual(shown(), "08:00", "another day's start")

        // Set by the person, it stays whatever day is chosen.
        setStart((hour: "3", minute: "00", period: "PM"))
        // The control in its row: iOS 17 takes no tap beside it.
        (day.buttons.firstMatch.exists ? day.buttons.firstMatch : day).tap()
        let today = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", Date.now.formatted(.dateTime.month(.wide).day()))).firstMatch
        XCTAssertTrue(today.waitForExistence(timeout: 5))
        today.tap()
        app.navigationBars["New Block"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(today.waitForNonExistence(timeout: 5))
        XCTAssertEqual(shown(), "15:00", "the start the person set")
    }

    func testTheDaySaysWhatItHoldsAndShowsFreeTime() throws {
        tab("Today")
        // Tomorrow, whose new block starts when the day starts and leaves free time around it
        // whenever the test runs: today's starts at the next hour, which near midnight is the
        // end of the day.
        app.buttons["Next Day"].tap()
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        try audit(.all, "block form", namedRows: true)
        name.tap()
        name.typeText("Deep work")
        // A new block's form adds, under the app's Add.
        app.buttons["Add"].tap()

        let summary = app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH 'Tomorrow. 1 block'"))
        XCTAssertTrue(summary.firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(cell(containing: "Deep work").exists)
        XCTAssertTrue(cell(containing: "Free").exists, "free time is a row")
        try audit()
    }

    func testAnEventIsSharedAsAFileThroughTheShareSheet() {
        tab("Today")
        app.buttons["Next Day"].tap()
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Dinner\n")
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "the keyboard went")
        // Under the fold on the smallest iPhone.
        if !app.buttons["Event"].exists { app.swipeUp() }
        app.buttons["Event"].tap()
        app.buttons["Add"].tap()
        let block = cell(containing: "Dinner")
        XCTAssertTrue(block.waitForExistence(timeout: 5))
        choose("Share Event", fromMenuOf: block)
        let sheet = app.otherElements["ActivityListView"].firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(sheet.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Dinner'")).firstMatch.waitForExistence(timeout: 5), app.debugDescription)
    }

    func testPrintAsksWhatAndOpensThePrintSheetAndABrailleFileGoesToFiles() {
        tab("Today")
        printing("day")
        // The system's own, in a process of its own on some versions: known by its Print button and Printer row.
        let printer = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Printer'")).firstMatch
        XCTAssertTrue(printer.waitForExistence(timeout: 20), app.debugDescription)
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.lifetime = .keepAlways
        add(shot)
        let cancel = app.buttons.matching(NSPredicate(format: "label IN {'Cancel', 'Close'}")).firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 5), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(printer.waitForNonExistence(timeout: 10))
        printing("a braille file")
        // Files, asking where to keep it.
        let save = app.buttons.matching(NSPredicate(format: "label IN {'Save', 'Move'}")).firstMatch
        XCTAssertTrue(save.waitForExistence(timeout: 20), app.debugDescription)
    }

    /// Print, from the day's buttons, then the first it offers that is said as `value`.
    private func printing(_ value: String) {
        let button = app.buttons["Print…"].exists ? app.buttons["Print…"] : app.buttons["Print"]
        XCTAssertTrue(button.waitForExistence(timeout: 5), app.debugDescription)
        button.tap()
        let choice = app.buttons.matching(NSPredicate(format: "value CONTAINS %@", value)).firstMatch
        XCTAssertTrue(choice.waitForExistence(timeout: 5), app.debugDescription)
        choice.tap()
    }

    func testABreakCanTakeTasksAndATimerPausesResumesAndStops() {
        add("read the paper")
        tab("Today")
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        // Return puts the keyboard away: left up, on the SE it covered the form up to just
        // under Takes tasks, and the tap on the switch turned nothing on.
        name.typeText("Train\n")
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "the keyboard went")
        // Its own start, not the form's next hour: the same whenever the test runs.
        setStart((hour: "11", minute: "00", period: "PM"))
        app.buttons["Break"].tap()
        // Dragged to, not flicked: on the SE a flick carried on past it, and a list has none of the rows gone by.
        let takes = app.switches["Takes tasks"].scrolledTo(in: app)
        // Still for a moment first: a tap while the form still glides after the swipe only
        // stops it, and on a runner the break was saved taking no tasks.
        // Up to six seconds: on a slow runner the glide outlasted three, and the tap, landing
        // while the form still moved, did not turn the switch on.
        var last = CGRect.null
        for _ in 0..<40 {
            guard takes.frame != last else { break }
            last = takes.frame
            usleep(150_000)
        }
        XCTAssertEqual(takes.value as? String, "0", "a break takes no tasks until set apart")
        // Tapped again while it stays off: a tap that lands as the form still glides only stops
        // the glide, and the switch is left as it was.
        let on = NSPredicate(format: "value == '1'")
        var turned = false
        for _ in 0..<3 {
            guard !turned else { break }
            takes.switches.firstMatch.tap()
            turned = XCTWaiter.wait(for: [expectation(for: on, evaluatedWith: takes)], timeout: 3) == .completed
        }
        XCTAssertTrue(turned, "Takes tasks was not turned on")
        app.buttons["Add"].tap()

        let block = app.cells.containing(NSPredicate(format: "value CONTAINS 'takes tasks'")).firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5), "the details say what differs from the kind")
        press("Assign a Task", onSwiped: block)
        app.row("read the paper").tap()
        XCTAssertTrue(app.alerts["Planned Length"].waitForExistence(timeout: 5))
        press(alertButton: "Save")

        let sitting = row("read the paper")
        let says = { [app] (text: String) in
            app!.cells.containing(NSPredicate(format: "label == 'read the paper' AND value CONTAINS %@", text)).firstMatch
                .waitForExistence(timeout: 5)
        }
        XCTAssertTrue(sitting.waitForExistence(timeout: 5))
        for (action, state) in [("Start Timer", "in progress"), ("Pause Timer", "paused"), ("Resume Timer", "in progress"),
                                ("Pause Timer", "paused"), ("Stop Timer", "worked")] {
            reveal(actionsOf: sitting)
            app.buttons[action].tap()
            XCTAssertTrue(says(state), "\(action) leaves it \(state)")
        }

        // A block with sittings under it folds, so they can be skipped past.
        press("Collapse", onSwiped: block)
        XCTAssertTrue(sitting.waitForNonExistence(timeout: 5), "collapsing hides the sittings")
        let collapsed = app.cells.containing(NSPredicate(format: "value CONTAINS 'collapsed'")).firstMatch
        XCTAssertTrue(collapsed.waitForExistence(timeout: 5), "the block says it is collapsed")
        press("Expand", onSwiped: collapsed)
        XCTAssertTrue(sitting.waitForExistence(timeout: 5), "expanding shows them again")
    }

    func testATaskCanBeAssignedToABlockAndTimed() {
        add("write the chapter")
        tab("Today")
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Writing")
        // Its own start, not the form's next hour: the same whenever the test runs.
        setStart((hour: "11", minute: "00", period: "PM"))
        app.buttons["Add"].tap()

        let block = cell(containing: "Writing")
        XCTAssertTrue(block.waitForExistence(timeout: 5))
        press("Assign a Task", onSwiped: block)
        app.row("write the chapter").tap()
        XCTAssertTrue(app.alerts["Planned Length"].waitForExistence(timeout: 5), "asks how long, and can be left empty")
        press(alertButton: "Save")

        let sitting = app.row("write the chapter")
        XCTAssertTrue(sitting.waitForExistence(timeout: 5))
        press("Start Timer", onSwiped: sitting)
        XCTAssertTrue(
            app.cells.containing(NSPredicate(format: "value CONTAINS 'in progress'")).firstMatch
                .waitForExistence(timeout: 5)
        )
    }

    // MARK: - Browse

    func testAProjectHoldsTheTasksAddedInIt() throws {
        tab("Browse")
        open("Projects")
        app.buttons["New Project"].tap()
        answer("Work", with: "Add")
        XCTAssertTrue(cell(containing: "Work").waitForExistence(timeout: 5))
        try audit()

        open("Work")
        app.buttons["New Task"].tap()
        let field = app.textViews["Task"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        // Quick add starts with the project, so the task lands in it.
        field.typeText("ship the release")
        app.buttons["Add"].tap()
        XCTAssertTrue(row("ship the release").waitForExistence(timeout: 5))
    }

    func testABrowseRowSaysItsNameOnceAndItsCountOnce() throws {
        tab("Browse")
        let projects = app.row("Projects")
        XCTAssertTrue(projects.waitForExistence(timeout: 5), "the label is the name alone")
        XCTAssertEqual(projects.value as? String, "1 project", "the count, once")
    }

    func testLabelsAndSavedFiltersCanBeMade() throws {
        tab("Browse")
        open("Labels")
        app.buttons["New Label"].tap()
        answer("calls", with: "Add")
        XCTAssertTrue(cell(containing: "calls").waitForExistence(timeout: 5))
        goBack()

        open("Saved Filters")
        app.buttons["New Saved Filter"].tap()
        answer("Urgent", with: "Next")
        // The query is in the filter language, so it is asked in a sheet that completes it.
        answerQuery("p1")
        XCTAssertTrue(cell(containing: "Urgent").waitForExistence(timeout: 5))
        try audit()
    }

    func testATrashedTaskCanBeRestoredFromTheTrash() {
        add("throw me away")
        let task = row("throw me away")
        XCTAssertTrue(task.waitForExistence(timeout: 5))
        // A task has more swipe actions than a phone's row shows; Move to Trash, the last, is
        // the task page's too (the swipe actions' list itself is SwipeActionTests').
        task.tap()
        let trash = app.buttons["Move to Trash"]
        for _ in 0..<6 {
            guard !trash.isHittable else { break }
            app.swipeUp()
        }
        // The page closes itself once its task is in the trash.
        trash.tap()
        XCTAssertTrue(task.waitForNonExistence(timeout: 5))

        tab("Browse")
        open("Trash")
        let trashed = row("throw me away")
        XCTAssertTrue(trashed.waitForExistence(timeout: 5))
        press("Restore", onSwiped: trashed)
        XCTAssertTrue(trashed.waitForNonExistence(timeout: 5))

        tab("Tasks")
        XCTAssertTrue(row("throw me away").waitForExistence(timeout: 5))
    }

    // MARK: - Settings

    /// Waits out a page's arrival. On iPad a page shown beside its list fades in after its
    /// bar is there, and an audit taken mid-fade measured its headings' grey against half a
    /// background: contrast, and once Dynamic Type, failed on text that reads fine once shown.
    private func settle() {
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
    }

    func testSettingsAndDevicesPassAnAudit() throws {
        tab("Settings")
        XCTAssertTrue(cell(containing: "Planning").waitForExistence(timeout: 5))
        try audit(.all, "settings")

        for page in ["Planning", "Reminders", "Backups", "Export and Import", "Accounts"] {
            reveal(page).tap()
            XCTAssertTrue(app.navigationBars[page].waitForExistence(timeout: 5))
            settle()
            if page == "Backups" {
                XCTAssertTrue(app.buttons["Choose a Folder for Backups…"].exists, "where they go is chosen here")
                XCTAssertTrue(app.buttons["Use the Default Folder"].exists)
            }
            // Planning's times are `NamedDatePicker`s, whose visible names are hidden as a
            // `NamedRow`'s are: the picker carries the name.
            try audit(.all, page, namedRows: ["Planning", "Reminders"].contains(page))
            goBack()
        }

        reveal("Devices and Sync").tap()
        let status = app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Not paired'"))
        XCTAssertTrue(status.firstMatch.waitForExistence(timeout: 10))
        try audit(.all, "devices")

        app.buttons["Pair a Device"].tap()
        XCTAssertTrue(app.buttons["Find a Device on This Network"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Wait with a Code"].exists)
        try audit(.all, "pairing")
    }

    func testExportAndImportOffersEraseEverythingDeletedAndConfirmingEmptiesTheTrash() throws {
        add("the secret")
        let task = row("the secret")
        XCTAssertTrue(task.waitForExistence(timeout: 5))
        task.tap()
        let trash = app.buttons["Move to Trash"]
        for _ in 0..<6 {
            guard !trash.isHittable else { break }
            app.swipeUp()
        }
        trash.tap()
        XCTAssertTrue(task.waitForNonExistence(timeout: 5))

        tab("Settings")
        // On Export and Import, where the core's pages put erasing what was deleted.
        reveal("Export and Import").tap()
        XCTAssertTrue(app.navigationBars["Export and Import"].waitForExistence(timeout: 5))
        let erase = app.buttons["Erase Everything Deleted"]
        for _ in 0..<6 {
            guard !erase.isHittable else { break }
            app.swipeUp()
        }
        XCTAssertTrue(erase.isHittable, "Export and Import offers Erase Everything Deleted")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH 'Takes what was deleted'")).firstMatch.exists, "the core's caption beneath it")
        settle()
        try audit(.all, "export and import with erasing")
        erase.tap()
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 5), "it asks first")
        XCTAssertTrue(alert.staticTexts.containing(NSPredicate(format: "label BEGINSWITH 'Permanently erase'")).firstMatch.exists, alert.debugDescription)
        press(alertButton: "Erase Everything Deleted")
        XCTAssertTrue(alert.waitForNonExistence(timeout: 5))
        goBack()

        tab("Browse")
        open("Trash")
        XCTAssertTrue(app.navigationBars["Trash"].waitForExistence(timeout: 5))
        settle()
        XCTAssertFalse(row("the secret").exists, "erased, so not in the trash")
    }

    func testTaskDetailLabelsAreSavedByName() throws {
        add("ring the bank")
        row("ring the bank").tap()
        let labels = app.field("Labels")
        XCTAssertTrue(labels.waitForExistence(timeout: 5))
        labels.tap()
        // Return puts the keyboard away, so the audit sees the form rather than the keyboard.
        labels.typeText("calls, errands\n")
        print("DETAILTREE\n\(app.debugDescription)")
        app.buttons["Save"].tap()
        XCTAssertTrue(
            app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'errands'")).firstMatch
                .waitForExistence(timeout: 5) || labels.value as? String == "calls, errands"
        )
        try audit(.all, "task detail", namedRows: true)
    }

    /// The Reminders page's default for a task with a due date, scrolled to. The page's row is
    /// found by its name alone: Settings lists five, and a slow runner took a minute and a half
    /// over `reveal`'s search through every cell's text.
    private func taskReminderDefault() -> XCUIElement {
        tab("Settings")
        let page = app.row("Reminders")
        XCTAssertTrue(page.waitForExistence(timeout: 10), app.debugDescription)
        page.tap()
        XCTAssertTrue(app.navigationBars["Reminders"].waitForExistence(timeout: 5))
        let field = app.field("Reminders for a task with a due date")
        for _ in 0..<6 {
            guard !(field.exists && field.isHittable) else { break }
            app.swipeUp()
        }
        XCTAssertTrue(field.waitForExistence(timeout: 5), app.debugDescription)
        return field
    }

    /// A default reminder the core refuses stays in its field with the core's reason beside it.
    /// The other half, a phrase saved, is its own test: together they ran past the three minutes
    /// a test is given on a slow runner.
    func testARefusedDefaultReminderStaysWithItsReason() {
        let field = taskReminderDefault()
        XCTAssertTrue(app.switches["Reminders on this device"].exists, "this device's own, beside the defaults")
        replace(field, with: "at end\n")
        let reason = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "counts from when it is due")).firstMatch
        XCTAssertTrue(reason.waitForExistence(timeout: 5), "the core's reason, with its field")
        XCTAssertEqual(field.value as? String, "at end", "what was typed stays")
    }

    /// The default reminders are phrases the core reads, saved on Return, never a keystroke at
    /// a time, and read back as the core says them.
    func testADefaultReminderIsAPhraseSavedOnReturn() {
        let field = taskReminderDefault()
        replace(field, with: "30m before\n")
        let saved = NSPredicate(format: "value == %@", "30m before due")
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: saved, evaluatedWith: field)], timeout: 5), .completed,
                       "read back as the core says it, not \(field.value ?? "nothing")")
    }

    /// Every settings page at the largest accessibility text size, kept as screenshots: what
    /// the audit can only estimate, shown.
    func testSettingsPagesAtTheLargestTextSize() {
        app.terminate()
        app.launchArguments += ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        tab("Settings")
        for page in ["Planning", "Reminders", "Backups", "Export and Import"] {
            reveal(page).tap()
            XCTAssertTrue(app.navigationBars[page].waitForExistence(timeout: 5))
            // The whole page, a screenful at a time.
            for part in 1...4 {
                let shot = XCTAttachment(screenshot: app.screenshot())
                shot.name = "\(page) at the largest text size, part \(part)"
                shot.lifetime = .keepAlways
                add(shot)
                app.swipeUp()
            }
            goBack()
        }
    }

    /// An empty code field asks for a code rather than reading the clipboard, and the
    /// system's Paste button beside it is how a copied code gets in.
    func testAnEmptyCodeAsksForOneAndThePasteButtonPastesIntoTheField() throws {
        // On the clipboard already: an empty field must not take it.
        let copied = "a code copied from somewhere else"
        UIPasteboard.general.string = copied
        tab("Settings")
        reveal("Devices and Sync").tap()
        app.buttons["Pair a Device"].tap()
        let entry = app.field("Code from the other device")
        XCTAssertTrue(entry.waitForExistence(timeout: 5))

        app.buttons["Pair Using This Code"].tap()
        let asked = app.alerts.staticTexts["Type or paste the code the other device shows."]
        XCTAssertTrue(asked.waitForExistence(timeout: 5), "no need_code: \(app.debugDescription)")
        XCTAssertEqual(entry.value as? String ?? "", "", "the clipboard was read")
        app.alerts.buttons["Close"].tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForNonExistence(timeout: 5))

        // The system's Paste control, named as VoiceOver says it, beside the field.
        let paste = app.buttons["Paste"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(paste.isHittable)
        // Its touch target judged by Apple's own check, which knows the area a finger can
        // hit; the frame XCUITest reports is what is drawn.
        try audit(.hitRegion, "pairing, its Paste button")
        XCTAssertEqual(paste.frame.midY, entry.frame.midY, accuracy: entry.frame.height, "not beside the field")
        let pasted = NSPredicate(format: "value == %@", copied)
        paste.tap()
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: pasted, evaluatedWith: entry)], timeout: 5), .completed,
                       "Paste left the field holding \(entry.value ?? "nothing")")
        try audit(.all, "pairing, with a code pasted")
    }

    /// Pairs with a device waiting in `lum pair --wait`, whose code arrives as `PAIR_CODE`
    /// (`TEST_RUNNER_PAIR_CODE` to xcodebuild). Skipped without one. Finding a device with no code
    /// is not tested: nothing here can look apart from whatever else looks on this network.
    func testPairingByCodeBringsTheOtherDevicesTasks() throws {
        guard let code = ProcessInfo.processInfo.environment["PAIR_CODE"], !code.isEmpty else {
            throw XCTSkip("no device is waiting to pair")
        }
        tab("Settings")
        open("Devices and Sync")
        app.buttons["Pair a Device"].tap()
        let entry = app.field("Code from the other device")
        XCTAssertTrue(entry.waitForExistence(timeout: 5))
        // Pasted with the system's Paste button, as a code sent from the other device arrives.
        UIPasteboard.general.string = code
        app.buttons["Paste"].tap()
        let pasted = NSPredicate(format: "value == %@", code)
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: pasted, evaluatedWith: entry)], timeout: 5), .completed,
                       "Paste left \(entry.value ?? "nothing")")
        app.buttons["Pair Using This Code"].tap()

        let yes = app.alerts.buttons["Yes, They Match"]
        XCTAssertTrue(yes.waitForExistence(timeout: 90), "the words never came")
        yes.tap()

        // Finished when the device list is back and names the other device — not before,
        // or the test ending would cut the pairing's goodbyes short.
        let other = app.cells.containing(NSPredicate(format: "value CONTAINS 'not synced yet' OR value CONTAINS 'last synced'"))
        XCTAssertTrue(other.firstMatch.waitForExistence(timeout: 60), "pairing never finished")

        tab("Tasks")
        XCTAssertTrue(row("written on the mac").waitForExistence(timeout: 30), "the first sync brought nothing")
    }

    // MARK: - Repetition, days and blocks

    /// Replaces whatever a field holds: a triple tap selects all of it, so typing replaces it.
    /// Replaces a field's text by deleting what is there first. Selecting it — a triple tap,
    /// or ⌘A — selected nothing on CI's simulators, and what was typed went in beside the old
    /// date.
    private func replace(_ field: XCUIElement, with text: String) {
        let old = (field.value as? String) ?? ""
        field.tap()
        for _ in old { field.typeKey(.rightArrow, modifierFlags: []) }
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: old.count) + text)
    }

    /// Sets the block form's Starts at through the wheels beside it, and closes them.
    private func setStart(_ start: (hour: String, minute: String, period: String)) {
        let picker = app.datePickers["Choose a Time"].firstMatch
        XCTAssertTrue(picker.waitForExistence(timeout: 5), app.debugDescription)
        picker.tap()
        let wheels = app.pickerWheels
        XCTAssertTrue(wheels.firstMatch.waitForExistence(timeout: 5), app.debugDescription)
        wheels.element(boundBy: 0).adjust(toPickerWheelValue: start.hour)
        wheels.element(boundBy: 1).adjust(toPickerWheelValue: start.minute)
        // Hour, minute and AM/PM, as the simulator's US English clock has them.
        wheels.element(boundBy: 2).adjust(toPickerWheelValue: start.period)
        let set = "\(start.hour):\(start.minute) \(start.period)"
        // The time shown is on the control inside the named picker.
        let chosen = picker.descendants(matching: .any).firstMatch
        // The clock puts a narrow no-break space before AM and PM.
        let shown = (chosen.value as? String)?.replacingOccurrences(of: "\u{202F}", with: " ")
        XCTAssertEqual(shown, set, "the start was not set")
        // The wheels are in a popover, which the first tap outside only closes: on iPad
        // that tap was Save's, and the form stayed. Closed first, as a person would.
        // Its dismiss region lies over everything, so the tap goes on the form's own title bar:
        // away from the popover, and inside the sheet, where a tap outside it on iPad closed
        // the whole form.
        let outside = app.descendants(matching: .any)["PopoverDismissRegion"].firstMatch
        if outside.exists { app.navigationBars["New Block"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }
        XCTAssertTrue(wheels.firstMatch.waitForNonExistence(timeout: 5), "the time's popover stayed open")
    }

    /// Adds a block today, starting where the form starts it (the next hour) unless `start`
    /// (11, 00, PM) says, for a test that needs the same block whenever it runs.
    private func addBlock(_ title: String, repeating: String? = nil, start: (hour: String, minute: String, period: String)? = nil) {
        tab("Today")
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText(title)
        if let start { setStart(start) }
        if let repeating {
            app.field("Repeats").scrolledTo(in: app).tap()
            app.field("Repeats").typeText(repeating)
        }
        // A new block's form adds, under the app's Add.
        app.buttons["Add"].tap()
        XCTAssertTrue(cell(containing: title).waitForExistence(timeout: 5))
    }

    func testARepetitionIsShownInWordsAndKeptThroughANewDate() {
        add("water plants every monday")
        row("water plants").tap()
        let repeats = app.field("Repeats")
        XCTAssertTrue(repeats.waitForExistence(timeout: 5))
        XCTAssertEqual(repeats.value as? String, "every monday", "words, not an RRULE")
        replace(app.field("Due"), with: "2026-12-10")
        app.buttons["Save"].tap()
        XCTAssertEqual(app.field("Due").value as? String, "2026-12-10")
        XCTAssertEqual(app.field("Repeats").value as? String, "every monday", "a new date keeps it")
    }

    func testACancelledDayIsListedAndCanBePutBack() throws {
        addBlock("Run", repeating: "every day")
        // Not one of the block's swipe actions, which are its primary ones: in its menu.
        choose("Cancel This Day", fromMenuOf: cell(containing: "Run"))
        let cancelled = app.cells.containing(NSPredicate(format: "value == 'cancelled for this day'")).firstMatch
        XCTAssertTrue(cancelled.waitForExistence(timeout: 5))
        try audit()
        press("Restore This Day", onSwiped: cancelled)
        XCTAssertTrue(cancelled.waitForNonExistence(timeout: 5))
        XCTAssertTrue(cell(containing: "Run").exists)
    }

    // MARK: - Reminders

    /// A block's Reminders lists the default, takes a phrase the core reads, asks again with
    /// the core's reason when it cannot read one, and an own reminder swipes Change Time and Remove Reminder.
    func testABlocksRemindersTakeAPhraseAndARefusedOneIsAskedAgainWithTheReason() throws {
        addBlock("Deep work")
        choose("Reminders", fromMenuOf: cell(containing: "Deep work"))
        XCTAssertTrue(app.navigationBars["Reminders for Deep work"].waitForExistence(timeout: 5))
        XCTAssertTrue(cell(containing: "5 minutes before it starts").waitForExistence(timeout: 5), app.debugDescription)
        try audit(.all, "reminders", overADay: true)
        app.buttons["Add Reminder"].tap()
        answer("when it feels right", with: "Add")
        let reason = app.alerts.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "is not a reminder")).firstMatch
        XCTAssertTrue(reason.waitForExistence(timeout: 5), "asked again, saying why")
        let field = app.alerts.textFields.firstMatch
        XCTAssertEqual(field.value as? String, "when it feels right", "with what was typed")
        // Emptied by the field's own Clear button: moving the caret key by key to delete
        // left CI's iPad waiting, a minute a key, for animations to finish.
        field.buttons["Clear text"].tap()
        field.typeText("10m after end")
        press(alertButton: "Add")
        let own = cell(containing: "10 minutes after it ends")
        XCTAssertTrue(own.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertFalse(cell(containing: "5 minutes before it starts").exists, "its own replaces the default")
        // Its time is changed over its own words, and the list stays.
        press("Change Time", onSwiped: own)
        let time = app.alerts.textFields.firstMatch
        XCTAssertTrue(time.waitForExistence(timeout: 5), "asked over the list")
        XCTAssertEqual(time.value as? String, "10m after end", "from what it is set for")
        time.buttons["Clear text"].tap()
        time.typeText("at end")
        press(alertButton: "Save")
        let changed = cell(containing: "When it ends")
        XCTAssertTrue(changed.waitForExistence(timeout: 5), app.debugDescription)
        press("Remove Reminder", onSwiped: changed)
        XCTAssertTrue(cell(containing: "5 minutes before it starts").waitForExistence(timeout: 5), "the default again")
    }

    func testUndoWorksFromTheDayToo() {
        addBlock("Deep work")
        app.navigationBars.buttons["Undo"].tap()
        XCTAssertTrue(cell(containing: "Deep work").waitForNonExistence(timeout: 5))
        app.navigationBars.buttons["Redo"].tap()
        XCTAssertTrue(cell(containing: "Deep work").waitForExistence(timeout: 5))
    }

    func testEveryBlockIsListedUnderBrowseAndAsksBeforeDeleting() throws {
        // Every day, so it is on today whatever day the test runs.
        addBlock("Standup", repeating: "every day")
        tab("Browse")
        open("Blocks")
        let standup = row("Standup")
        XCTAssertTrue(standup.waitForExistence(timeout: 5))
        XCTAssertTrue((standup.value as? String)?.contains("every day") == true, "\(standup.value ?? "")")
        try audit()
        standup.tap()
        XCTAssertEqual(app.field("Repeats").scrolledTo(in: app).value as? String, "every day")
        // The sheet's close button: "Cancel" on iPhone, an X called "Close" on iPad.
        app.buttons.matching(NSPredicate(format: "label IN {'Cancel', 'Close'}")).firstMatch.tap()
        press("Delete Block", onSwiped: standup)
        press(alertButton: "Delete Block")
        XCTAssertTrue(standup.waitForNonExistence(timeout: 5))
    }

    func testASittingsPlannedLengthIsAskedForShownAndCleared() {
        add("draft")
        addBlock("Focus")
        reveal(actionsOf: cell(containing: "Focus"))
        app.buttons["Assign a Task"].tap()
        app.row("draft").tap()
        let minutes = app.alerts.textFields["Planned length"]
        XCTAssertTrue(minutes.waitForExistence(timeout: 5))
        minutes.typeText("45m")
        press(alertButton: "Save")

        let planned = app.cells.containing(NSPredicate(format: "value CONTAINS 'planned for 45 minutes'")).firstMatch
        XCTAssertTrue(planned.waitForExistence(timeout: 5))
        choose("Planned Length", fromMenuOf: planned)
        // Emptied, for no planned length.
        let length = app.alerts.textFields["Planned length"]
        XCTAssertTrue(length.waitForExistence(timeout: 5))
        length.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 6))
        press(alertButton: "Save")
        XCTAssertTrue(planned.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.row("draft").exists)
    }

    func testUndoIsOfferedOnBrowseScreensToo() throws {
        tab("Browse")
        open("Projects")
        app.buttons["New Project"].tap()
        answer("Work", with: "Add")
        let work = app.row("Work")
        XCTAssertTrue(work.waitForExistence(timeout: 5))
        app.navigationBars.buttons["Undo"].tap()
        XCTAssertTrue(work.waitForNonExistence(timeout: 5), "undone without leaving Browse")
        app.navigationBars.buttons["Redo"].tap()
        XCTAssertTrue(work.waitForExistence(timeout: 5))
    }

    func testATaskIsPutInABlockFromItsOwnPage() {
        add("draft")
        // 11 PM for the default hour: Put in a Block leaves out blocks already over, and one
        // ending at midnight is never over on its own day.
        addBlock("Focus", start: (hour: "11", minute: "00", period: "PM"))
        tab("Tasks")
        row("draft").tap()
        // Far down the form, and SwiftUI makes rows only once they are on screen.
        let put = app.buttons["Put in a Block"]
        for _ in 0..<6 {
            guard !put.exists else { break }
            app.swipeUp()
        }
        put.tap()
        let block = app.cells.containing(NSPredicate(format: "label CONTAINS 'Focus'")).firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5), "the week's work blocks, listed")
        block.tap()
        XCTAssertTrue(app.alerts["Planned Length"].waitForExistence(timeout: 5))
        press(alertButton: "Save")
        XCTAssertTrue(app.alerts.firstMatch.waitForNonExistence(timeout: 5))
        // The details' State line, the core's, no longer says it is in no block.
        XCTAssertTrue(app.staticTexts["State"].waitForExistence(timeout: 5), app.debugDescription)
        let unassigned = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'unassigned' OR value CONTAINS 'unassigned'")).firstMatch
        XCTAssertTrue(unassigned.waitForNonExistence(timeout: 5), "in a block now")
        // The task's page hides the tab bar; back to the list first.
        goBack()
        tab("Today")
        XCTAssertTrue(app.row("draft").waitForExistence(timeout: 5))
    }

    func testATaskIsPutInABlockOnAnotherDayByTypingTheDay() {
        add("draft")
        addBlock("Focus", repeating: "every day", start: (hour: "11", minute: "00", period: "PM"))
        tab("Tasks")
        row("draft").tap()
        let put = app.buttons["Put in a Block"]
        for _ in 0..<6 {
            guard !put.exists else { break }
            app.swipeUp()
        }
        put.tap()
        let another = app.cells.containing(NSPredicate(format: "label CONTAINS 'Another Day'")).firstMatch
        XCTAssertTrue(app.cells.firstMatch.waitForExistence(timeout: 5))
        for _ in 0..<6 {
            guard !(another.exists && another.isHittable) else { break }
            app.swipeUp()
        }
        another.tap()
        let day = app.field("Day")
        XCTAssertTrue(day.waitForExistence(timeout: 5))
        // The control in its row: iOS 17 takes no tap beside it.
        (day.buttons.firstMatch.exists ? day.buttons.firstMatch : day).tap()
        day.typeText("in 20 days\n")
        // That day's blocks, asked once the day's sheet has gone, and staying.
        XCTAssertTrue(day.waitForNonExistence(timeout: 5))
        let block = app.cells.containing(NSPredicate(format: "label CONTAINS 'Focus'")).firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5), "that day's blocks, offered:\n\(app.debugDescription)")
        XCTAssertFalse(block.waitForNonExistence(timeout: 2))
        block.tap()
        XCTAssertTrue(app.alerts["Planned Length"].waitForExistence(timeout: 5))
        press(alertButton: "Save")
        XCTAssertTrue(app.alerts.firstMatch.waitForNonExistence(timeout: 5))
    }

    // MARK: - The planner

    func testPlanTheDayIsADayActionWhoseScreenPlansWhatIsChecked() throws {
        add("write the report p1")
        tab("Today")
        // Tomorrow, so its block is still to come whenever the test runs.
        app.buttons["Next Day"].tap()
        app.buttons["New Block"].tap()
        let name = app.field("Name")
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Writing")
        // A new block's form adds, under the app's Add.
        app.buttons["Add"].tap()
        XCTAssertTrue(cell(containing: "Writing").waitForExistence(timeout: 5))

        app.buttons["Day Actions"].tap()
        app.buttons["Plan the Day"].tap()
        XCTAssertTrue(app.navigationBars["Plan the Day"].waitForExistence(timeout: 5))
        let sitting = app.switches.containing(NSPredicate(format: "label BEGINSWITH 'write the report goes in Writing'")).firstMatch
        XCTAssertTrue(sitting.waitForExistence(timeout: 5), "each sitting a check box named by its sentence")
        XCTAssertEqual(sitting.value as? String, "1", "checked to begin with")
        try audit(.all, "plan the day")
        app.buttons["Plan the Ones Checked"].tap()
        XCTAssertTrue(app.navigationBars["Plan the Day"].waitForNonExistence(timeout: 5), "nothing more to plan, so it closes")
        XCTAssertTrue(app.row("write the report").waitForExistence(timeout: 5))
    }
}

extension XCUIApplication {
    /// The field named `label`, of one line or several: before iOS 18 SwiftUI's own that can grow is
    /// a text view, and since then a text field.
    func field(_ label: String) -> XCUIElement {
        descendants(matching: .any).matching(NSPredicate(
            format: "elementType IN %@ AND (label == %@ OR identifier == %@ OR placeholderValue == %@)",
            [XCUIElement.ElementType.textField, .textView].map(\.rawValue), label, label, label
        )).firstMatch
    }
}

extension XCUIElement {
    /// The element, the form under it scrolled up until it is there: an iPad's sheet makes only the
    /// rows it shows, and the block form's day and start each have a line and a picker.
    func scrolledTo(in app: XCUIApplication) -> XCUIElement {
        // Dragged above where a keyboard stands, and held before it is let go: a flick carries on past
        // a field, which a list then has no more.
        let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.42))
        let to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2))
        // Clear of the screen's foot too, where iOS 17 takes a tap for its own.
        for _ in 0..<12 where !(exists && isHittable && frame.maxY < app.frame.maxY - 34) {
            // Gone past, under the bar at the top, it is pulled back down.
            let past = exists && frame.midY < app.frame.height * 0.2
            (past ? to : from).press(forDuration: 0.05, thenDragTo: past ? from : to, withVelocity: .default, thenHoldForDuration: 0.2)
        }
        return self
    }

    /// Whether the value comes to `value` in time: what fills it is a turn of the app's.
    func waitForValue(_ value: String, timeout: TimeInterval = 5) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if (self.value as? String) == value { return true }
            usleep(100_000)
        }
        return false
    }
}
