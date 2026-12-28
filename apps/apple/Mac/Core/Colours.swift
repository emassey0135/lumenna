import AppKit
import SwiftUI

/// Whether Increase Contrast is on, which the app's colours follow as the system's do.
private var increasedContrast: Bool {
    NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
}

private func isDark(_ appearance: NSAppearance) -> Bool {
    appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
}

extension NSColor {
    /// Secondary text that still reads. The system's `secondaryLabelColor` is about half
    /// opacity, under the 4.5 to 1 text needs; with Increase Contrast it is full text colour.
    static let quietLabel = NSColor(name: "quietLabel") { _ in
        increasedContrast ? .labelColor : NSColor.labelColor.withAlphaComponent(0.78)
    }

    /// The app's accent, as on the phone (`Shades.tint`).
    static let lumennaTint = NSColor(name: "lumennaTint") { appearance in
        NSColor(Shades.tint.pick(dark: isDark(appearance), contrast: increasedContrast))
    }

    /// Red for overdue (`Shades.warning`), never the only signal: the word is beside it.
    static let warningLabel = NSColor(name: "warningLabel") { appearance in
        NSColor(Shades.warning.pick(dark: isDark(appearance), contrast: increasedContrast))
    }

    private convenience init(_ shade: Shades.RGB) {
        self.init(red: shade.red, green: shade.green, blue: shade.blue, alpha: 1)
    }
}

/// The colour of a list row's second line: quiet, or the overdue red, until the row is selected
/// in the list with focus. The highlight is then the accent's blue, on which the quiet grey was
/// near black in light mode; the system turns a row's `.primary` text white there, and this too.
private struct RowDetailColour: ViewModifier {
    let colour: Color
    @Environment(\.backgroundProminence) private var prominence

    func body(content: Content) -> some View {
        content.foregroundStyle(prominence == .increased ? AnyShapeStyle(.primary) : AnyShapeStyle(colour))
    }
}

extension View {
    func rowDetailColour(_ colour: Color = .quietLabel) -> some View {
        modifier(RowDetailColour(colour: colour))
    }
}
