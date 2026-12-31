import Network
import XCTest

/// Signing in to a calendar service on a page of its own, which comes back to the app: the system's sheet
/// and Safari in it are the real ones, and the service is this test's, on a port of the simulator's.
final class SignInUITests: XCTestCase {
    private var app: XCUIApplication!
    private var service: Service!

    override func setUpWithError() throws {
        continueAfterFailure = false
        service = try Service()
        app = XCUIApplication()
        app.launchEnvironment["LUMENNA_TEST_PROFILE"] = UUID().uuidString
        app.launchEnvironment["LUMENNA_NO_ANIMATIONS"] = "1"
        app.launchEnvironment["LUMENNA_TEST_SIGN_IN"] = "http://127.0.0.1:\(service.port)"
        app.launch()
    }

    override func tearDown() {
        service?.close()
    }

    func testGoogleIsSignedInToOnItsPageWhichComesBackToTheApp() {
        if UIDevice.current.userInterfaceIdiom == .pad {
            // The sidebar's place, which is there off the screen while the sidebar is hidden.
            let settings = app.row("Settings")
            if !(settings.waitForExistence(timeout: 5) && settings.isHittable) { app.buttons["Show Sidebar"].firstMatch.tap() }
            settings.tap()
        } else {
            app.tabBars.buttons["Settings"].tap()
        }
        let accounts = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Accounts'")).firstMatch
        for _ in 0..<6 where !accounts.isHittable { app.swipeUp() }
        accounts.tap()

        // Closed at the system's own question, nothing is signed in and nothing is left waiting.
        openPage()
        system("Cancel")
        XCTAssertTrue(app.buttons["Add Calendar Account"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertFalse(app.alerts.firstMatch.exists, app.debugDescription)
        XCTAssertEqual(service.asked("/token"), 0)

        openPage()
        system("Continue")
        let allow = app.webViews.links["Allow"].firstMatch
        XCTAssertTrue(allow.waitForExistence(timeout: 30), app.debugDescription)
        allow.tap()
        let account = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'kim@example.com'")).firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 30), app.debugDescription)
        XCTAssertFalse(app.webViews.firstMatch.exists, "the page has gone")
        XCTAssertEqual(service.asked("/token"), 1)
    }

    /// Asks to sign in to Google, as far as its page.
    private func openPage() {
        let add = app.buttons["Add Calendar Account"]
        for _ in 0..<6 where !add.isHittable { app.swipeUp() }
        add.tap()
        let google = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Google'")).firstMatch
        XCTAssertTrue(google.waitForExistence(timeout: 5), app.debugDescription)
        google.tap()
        let open = app.buttons["Open Page"]
        XCTAssertTrue(open.waitForExistence(timeout: 5), app.debugDescription)
        open.tap()
    }

    /// Answers the system, which asks whether the app may use the service to sign in.
    private func system(_ answer: String) {
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let button = springboard.alerts.buttons[answer].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 15), springboard.debugDescription)
        // Still arriving, it takes no tap.
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        button.tap()
        XCTAssertTrue(button.waitForNonExistence(timeout: 5), "it is asked once: \(springboard.debugDescription)")
    }
}

/// A service that signs anybody in who presses Allow, and has one calendar with nothing in it.
private final class Service: @unchecked Sendable {
    private let listener: NWListener
    private let lock = NSLock()
    private var paths: [String] = []
    private(set) var port: UInt16 = 0

    init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        let ready = DispatchSemaphore(value: 0)
        listener.stateUpdateHandler = { if case .ready = $0 { ready.signal() } }
        listener.newConnectionHandler = { [weak self] connection in
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, _, _ in
                guard let self, let line = data.flatMap({ String(data: $0, encoding: .utf8) })?.split(separator: "\r\n").first else { return connection.cancel() }
                let target = String(line.split(separator: " ").dropFirst().first ?? "/")
                connection.send(content: Data(self.answer(target).utf8), completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        listener.start(queue: .global(qos: .userInteractive))
        guard ready.wait(timeout: .now() + 10) == .success, let port = listener.port?.rawValue else { throw URLError(.cannotConnectToHost) }
        self.port = port
    }

    func close() { listener.cancel() }

    /// How often `path` was asked for.
    func asked(_ path: String) -> Int {
        lock.withLock { paths.filter { $0 == path }.count }
    }

    private func answer(_ target: String) -> String {
        let asked = URLComponents(string: target)
        lock.withLock { paths.append(asked?.path ?? "") }
        let named = { (name: String) in asked?.queryItems?.first { $0.name == name }?.value ?? "" }
        var (kind, body) = ("application/json", "{\"items\": []}")
        switch asked?.path {
        case "/authorize":
            kind = "text/html; charset=utf-8"
            body = "<!DOCTYPE html><title>Sign in</title><h1>May Lumenna see your calendars?</h1><p><a href=\"\(named("redirect_uri"))?state=\(named("state"))&amp;code=c\">Allow</a></p>"
        case "/token":
            body = "{\"access_token\": \"a\", \"refresh_token\": \"r\", \"expires_in\": 3600}"
        case "/users/me/calendarList":
            body = "{\"items\": [{\"id\": \"kim@example.com\", \"summary\": \"kim@example.com\", \"primary\": true, \"selected\": true, \"accessRole\": \"owner\", \"timeZone\": \"UTC\"}]}"
        default: break
        }
        return "HTTP/1.1 200 OK\r\nContent-Type: \(kind)\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
    }
}
