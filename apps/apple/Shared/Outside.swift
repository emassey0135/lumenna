import Foundation
import LumennaApp
#if os(macOS)
import AppKit
#elseif os(watchOS)
import WatchKit
#else
import UIKit
#endif

/// Opening a block's meeting or its place (`Turn.opening`): in whatever the person has for it, the
/// meeting's own app, the browser, Maps, the phone.
enum Outside {
    /// Opens the first address of `opening` this device has something for, or says why it opened none.
    static func open(_ opening: LumennaApp.Opening) {
        first(of: opening.addresses.compactMap(URL.init(string:)), or: opening.unopened)
    }

    #if os(watchOS)
    /// What is offered to the iPhone, kept while it is: an activity let go is offered no more.
    private static var offered: NSUserActivity?

    /// A watch opens a map and a number to call itself, and has no browser: a web address is left for
    /// the iPhone by Handoff, which its app switcher offers, and that is said.
    private static func first(of urls: [URL], or unopened: String) {
        if let own = urls.first(where: { ["maps", "tel"].contains($0.scheme?.lowercased()) }) {
            return WKApplication.shared().openSystemURL(own)
        }
        guard let web = urls.first(where: { ["http", "https"].contains($0.scheme?.lowercased()) }) else {
            return Announcer.say(unopened)
        }
        let activity = NSUserActivity(activityType: NSUserActivityTypeBrowsingWeb)
        activity.webpageURL = web
        activity.isEligibleForHandoff = true
        activity.becomeCurrent()
        offered = activity
        Announcer.say(Wording.onTheIphone)
    }
    #else
    private static func first(of urls: [URL], or unopened: String) {
        guard let url = urls.first else { return Announcer.say(unopened) }
        let next = { (opened: Bool) in
            if !opened { first(of: Array(urls.dropFirst()), or: unopened) }
        }
        #if os(macOS)
        NSWorkspace.shared.open(url, configuration: NSWorkspace.OpenConfiguration()) { _, failure in
            DispatchQueue.main.async { next(failure == nil) }
        }
        #else
        UIApplication.shared.open(url, options: [:], completionHandler: next)
        #endif
    }
    #endif
}
