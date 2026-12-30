import XCTest

/// Lumenna in the share sheet, from Safari: the extension's own form, over the store the app made in
/// the App Group. The simulator's own store, so never run on a person's device.
final class ShareUITests: XCTestCase {
    func testAPageSharedFromSafariIsReadBackAndAdded() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("adds to the device's own store")
        #endif
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom == .pad, "the same form, and Safari's buttons are elsewhere")
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchEnvironment["LUMENNA_NO_SYNC"] = "1"
        app.launch()
        XCTAssertTrue(app.buttons["Tasks"].firstMatch.waitForExistence(timeout: 20))
        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        safari.launch()
        safari.open(try XCTUnwrap(URL(string: "https://example.com/")))
        // In the page's menu on a phone, or before iOS 26 on its toolbar.
        let menu = safari.buttons["MoreMenuButton"].firstMatch
        if #available(iOS 26, *) { XCTAssertTrue(menu.waitForExistence(timeout: 20)) }
        let share = safari.buttons["Share"].firstMatch
        if !share.waitForExistence(timeout: 5) { press(menu, toShow: share, in: safari) }
        let lumenna = safari.cells["Lumenna"].firstMatch, more = safari.cells["More"].firstMatch
        press(share, toShow: safari.cells.matching(NSPredicate(format: "label IN {'Lumenna', 'More'} OR identifier IN {'Lumenna', 'More'}")).firstMatch, in: safari)
        // Not yet one of the person's favourites.
        if !lumenna.waitForExistence(timeout: 3) { press(more, toShow: lumenna, in: safari) }
        lumenna.tap()
        let line = safari.field("Task")
        XCTAssertTrue(line.waitForExistence(timeout: 10), safari.debugDescription)
        XCTAssertEqual(line.value as? String, "Example Domain https://example.com/")
        let add = safari.navigationBars.buttons["Add"].firstMatch
        wait(for: [expectation(for: NSPredicate(format: "enabled == true"), evaluatedWith: add)], timeout: 10)
        add.tap()
        XCTAssertTrue(add.waitForNonExistence(timeout: 10))
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
        // Tapped as the app is still coming back over Safari, another tab can be what is under it.
        let tasks = app.buttons["Tasks"].firstMatch
        for _ in 0..<3 where !tasks.isSelected {
            tasks.tap()
            _ = tasks.wait(for: \.isSelected, toEqual: true, timeout: 3)
        }
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Example Domain'")).firstMatch.waitForExistence(timeout: 10), app.debugDescription)
    }
    /// Presses `button` until what it opens is there: on a machine busy enough, Safari takes a press
    /// as its page still loads and opens nothing.
    private func press(_ button: XCUIElement, toShow shown: XCUIElement, in safari: XCUIApplication) {
        for _ in 0..<3 where !shown.exists {
            if button.exists, button.isHittable { button.tap() }
            _ = shown.waitForExistence(timeout: 10)
        }
        XCTAssertTrue(shown.exists, safari.debugDescription)
    }
}
