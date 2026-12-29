import Foundation
import LumennaApp

/// The store, as an extension (a widget, the share sheet) may touch it: opened afresh for one piece of work and let go before it
/// returns, never held while it is suspended (iOS ends a process that is suspended with a
/// lock on a file in a group, `0xdead10cc`), and never made: one an extension made in the group would
/// keep the app's from moving there (`AppGroup.profile`).
enum GlanceStore {
    /// The store's file in its directory, as the core names it.
    static let file = "lumenna.sqlite"

    /// The store in `directory`, opened afresh, if the app has made one there.
    static func open(_ directory: URL?) throws -> LumennaApp.Device {
        guard let directory, FileManager.default.fileExists(atPath: directory.appendingPathComponent(file).path) else {
            throw CocoaError(.fileNoSuchFile)
        }
        return try LumennaApp.Device(directory: directory.path)
    }

    /// `body` on the store in `directory`, closed again once it returns (nothing else holds the
    /// device, and `body` may keep nothing of it); `nil` where there is no store.
    static func visit<T>(_ directory: URL?, _ body: (LumennaApp.Device) throws -> T) throws -> T? {
        guard let directory, FileManager.default.fileExists(atPath: directory.appendingPathComponent(file).path) else { return nil }
        return try body(try open(directory))
    }
}
