import XCTest
@testable import Lumenna

/// What only macOS does for a hook in the App Store edition (`Mac/Core/Hooks.swift`), the same code in this
/// one: a script of the person's from the folder a sandboxed app may run them from. Never where the person's
/// own scripts and shortcuts are.
final class MacHooksTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["DEVICE_DATA"] == nil, "this Mac's own scripts are its person's")
    }

    func testAScriptIsRunByItsNameWithWhatItIsGivenAndTheEventOnItsInput() throws {
        let folder = try FileManager.default.url(for: .applicationScriptsDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let script = folder.appendingPathComponent("told.sh")
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("told \(UUID().uuidString)")
        try "#!/bin/sh\n{ echo \"$1\"; cat; } > \"$2\"\nexit $3\n".write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        defer { [script, out].forEach { try? FileManager.default.removeItem(at: $0) } }

        XCTAssertNil(HookHands().script(line: ["told.sh", "a title; not a command", out.path, "0"], input: "{\"event\":\"task-added\"}"))
        XCTAssertEqual(try String(contentsOf: out, encoding: .utf8), "a title; not a command\n{\"event\":\"task-added\"}")
        XCTAssertNotNil(HookHands().script(line: ["told.sh", "", out.path, "3"], input: ""), "one that failed says so")
        for outside in ["no such.sh", "../\(folder.lastPathComponent)/told.sh", "/bin/ls", "..", ""] {
            XCTAssertEqual(HookHands().script(line: [outside], input: ""), Wording.hooks.noScript, outside)
        }
    }

    func testAShortcutThatCannotBeRunSaysWhy() {
        XCTAssertNotNil(HookHands().shortcut(name: "no such shortcut", input: "{}"))
        XCTAssertNil(HookHands.failure(0, nil))
        XCTAssertEqual(HookHands.failure(Int(errAEEventWouldRequireUserConsent), nil), Wording.hooks.shortcutsOff)
        XCTAssertEqual(HookHands.failure(Int(errAENoSuchObject), nil), Wording.hooks.noShortcut)
        XCTAssertEqual(HookHands.failure(-1, "why"), "why")
    }
}
