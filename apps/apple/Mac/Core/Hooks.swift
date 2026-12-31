import Foundation
import LumennaApp
import UserNotifications

/// What this Mac does for this device's hooks that only macOS can (`HookHands`): notifications, and, in the
/// App Store edition, which may start no program by itself, a script of the person's and a shortcut.
///
/// The core calls these on a thread of its own and waits, so waiting for the system here blocks nothing.
/// Each gives back why it could not, or nothing.
final class HookHands: LumennaApp.HookHands {
    /// How long what is run is waited for, as the core waits for a program, and then left to go on.
    private static let patience: TimeInterval = 60

    func abilities() -> LumennaApp.HookAbilities {
        #if APP_STORE
        LumennaApp.HookAbilities(runs: true, programs: .scripts, shortcuts: true, apps: false)
        #else
        LumennaApp.HookAbilities(runs: true, programs: .any, shortcuts: true, apps: false)
        #endif
    }

    func apps() -> [LumennaApp.HookApp] { [] }

    /// Always running, it looks of itself.
    func changed() {}

    func message(package: String, message: String, told: [LumennaApp.AutomationGiven]) -> String? { nil }

    func notify(text: String) -> String? {
        let centre = UNUserNotificationCenter.current()
        // Asked and not answered in time, none was shown.
        return Self.wait(orElse: Wording.hooks.notificationsOff) { done in
            let show = { (allowed: Bool) in
                guard allowed else { return done(Wording.hooks.notificationsOff) }
                let content = UNMutableNotificationContent()
                content.body = text
                content.sound = .default
                centre.add(UNNotificationRequest(identifier: "hook \(UUID().uuidString)", content: content, trigger: nil)) { error in
                    done(error?.localizedDescription)
                }
            }
            // The UI tests' copy never asks: the system's question would stand over the window under test.
            guard ProcessInfo.processInfo.environment["LUMENNA_TEST_PROFILE"] == nil else {
                return centre.getNotificationSettings { show($0.authorizationStatus == .authorized) }
            }
            // Asked for once the first hook shows one, or is tried.
            centre.requestAuthorization(options: [.alert, .sound]) { allowed, _ in show(allowed) }
        }
    }

    // MARK: The App Store edition

    /// Scripts the person put in the one folder a sandboxed app may run them from, and may not write to.
    func script(line: [String], input: String) -> String? {
        // A name alone: a path would leave the folder.
        var folderNamed: ObjCBool = false
        guard let name = line.first, !name.isEmpty, !name.contains("/"),
              let folder = try? FileManager.default.url(for: .applicationScriptsDirectory, in: .userDomainMask, appropriateFor: nil, create: true),
              case let file = folder.appendingPathComponent(name), FileManager.default.fileExists(atPath: file.path, isDirectory: &folderNamed), !folderNamed.boolValue
        else { return Wording.hooks.noScript }
        do {
            let task = try NSUserUnixTask(url: file)
            let given = Pipe()
            task.standardInput = given.fileHandleForReading
            return Self.wait { done in
                task.execute(withArguments: Array(line.dropFirst())) { error in done(error?.localizedDescription) }
                // On a thread of its own, for one that reads nothing.
                DispatchQueue.global(qos: .utility).async {
                    try? given.fileHandleForWriting.write(contentsOf: Data(input.utf8))
                    try? given.fileHandleForWriting.close()
                }
            }
        } catch {
            return error.localizedDescription
        }
    }

    /// A shortcut run by Shortcuts Events, with no window: `run shortcut "<name>" with input "<input>"`. An
    /// event of its own, not a script in AppleScript, which only the main thread may run.
    func shortcut(name: String, input: String) -> String? {
        let shortcut = NSAppleEventDescriptor.record().coerce(toDescriptorType: typeAERecord) ?? .record()
        shortcut.setDescriptor(NSAppleEventDescriptor(typeCode: Self.code("srct")), forKeyword: AEKeyword(keyAEDesiredClass))
        shortcut.setDescriptor(NSAppleEventDescriptor(enumCode: OSType(formName)), forKeyword: AEKeyword(keyAEKeyForm))
        shortcut.setDescriptor(NSAppleEventDescriptor(string: name), forKeyword: AEKeyword(keyAEKeyData))
        shortcut.setDescriptor(.null(), forKeyword: AEKeyword(keyAEContainer))
        guard let object = shortcut.coerce(toDescriptorType: typeObjectSpecifier) else { return Wording.hooks.noShortcut }
        let event = NSAppleEventDescriptor(
            eventClass: Self.code("srct"), eventID: Self.code("run "),
            targetDescriptor: NSAppleEventDescriptor(bundleIdentifier: "com.apple.shortcuts.events"),
            returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID)
        )
        event.setParam(object, forKeyword: keyDirectObject)
        event.setParam(NSAppleEventDescriptor(string: input), forKeyword: Self.code("inpt"))
        do {
            let answer = try event.sendEvent(options: [.waitForReply, .neverInteract], timeout: Self.patience)
            return Self.failure(Int(answer.paramDescriptor(forKeyword: keyErrorNumber)?.int32Value ?? 0), answer.paramDescriptor(forKeyword: keyErrorString)?.stringValue)
        } catch {
            return Self.failure((error as NSError).code, error.localizedDescription)
        }
    }

    /// Why an event was refused, in words, or nothing where it was not.
    static func failure(_ code: Int, _ said: String?) -> String? {
        switch code {
        // Still running after `patience`: it goes on by itself.
        case 0, errAETimeout: nil
        case errAEEventNotPermitted, errAEEventWouldRequireUserConsent: Wording.hooks.shortcutsOff
        case errAENoSuchObject: Wording.hooks.noShortcut
        default: said ?? "\(code)"
        }
    }

    private static func code(_ text: String) -> FourCharCode { text.utf8.reduce(0) { $0 << 8 | FourCharCode($1) } }

    /// Waits for `work` to say what came of it, a while, then taking it to be `orElse`.
    private static func wait(orElse: String? = nil, _ work: (@escaping (String?) -> Void) -> Void) -> String? {
        let ended = DispatchSemaphore(value: 0)
        let said = Said()
        work { why in
            said.why = why
            ended.signal()
        }
        return ended.wait(timeout: .now() + patience) == .success ? said.why : orElse
    }

    private final class Said: @unchecked Sendable { var why: String? }
}
