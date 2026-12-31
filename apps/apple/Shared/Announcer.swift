import Foundation
#if os(macOS)
import AppKit
#else
import SwiftUI
#endif
import LumennaApp

/// Saying what happened: every change of state is announced, not left to be noticed. One for
/// every Apple app, so none says an empty part or recases what the core worded.
enum Announcer {
    /// What waits to be said while a question closes by itself, in order; nil while none does.
    private static var held: [(text: String, from: AppModel?)]?

    /// Keeps what is said until `release`: a question taken down moves VoiceOver as it goes, which
    /// cuts off what was said with it, and that is why it went.
    static func hold() {
        if held == nil { held = [] }
    }

    /// Says what was kept, now that nothing is moving.
    static func release() {
        let waiting = held ?? []
        held = nil
        for said in waiting { say(said.text, from: said.from) }
    }

    /// Speaks a sentence after whatever VoiceOver is saying now, rather than cutting it off —
    /// so it follows the element focus has just moved to, instead of being lost under it — and
    /// shows it (`Said`) for whoever reads rather than listens: on the window `from` draws, where one
    /// screen said it, else on every one.
    static func say(_ text: String, from model: AppModel? = nil) {
        guard !text.isEmpty else { return }
        guard held == nil else { held?.append((text, model)); return }
        Said.post(text, from: model)
        #if os(macOS)
        let element = NSApp.keyWindow ?? NSApp.mainWindow ?? NSApp as Any
        NSAccessibility.post(
            element: element,
            notification: .announcementRequested,
            userInfo: [
                .announcement: text,
                .priority: NSAccessibilityPriorityLevel.medium.rawValue,
            ]
        )
        #else
        let queued = NSAttributedString(string: text, attributes: [.accessibilitySpeechQueueAnnouncement: true])
        AccessibilityNotification.Announcement(queued).post()
        #endif
    }

    /// Says a result's announcement, then each notice, as the core joins what is said in a row.
    static func say(_ announcement: String, notices: [String]) {
        say(LumennaApp.saidTogether(parts: [announcement] + notices))
    }
}
