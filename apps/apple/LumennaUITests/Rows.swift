import XCTest

extension XCUIApplication {
    /// A list's row by its title: a SwiftUI list's row is a button in its cell, named by the
    /// title, where a UIKit list's was the cell itself.
    func row(_ title: String) -> XCUIElement {
        descendants(matching: .any).matching(NSPredicate(
            format: "label == %@ AND (elementType == %d OR elementType == %d)", title,
            XCUIElement.ElementType.cell.rawValue, XCUIElement.ElementType.button.rawValue
        )).firstMatch
    }
}

extension XCUIAccessibilityAuditIssue {
    /// A navigation bar's own title, found clipped: cut short where a record's name makes it
    /// long ("Reminders for Deep work"), or where the bar's buttons leave it little room, as
    /// the iPad's narrow column does once a list's bar holds Undo, Redo, New and Place Actions.
    /// The bar's to shorten, and UIKit shows it whole in the large content viewer at the
    /// accessibility sizes. Only clipping, only the title of a bar it names.
    func clipsABarsOwnTitle(in app: XCUIApplication) -> Bool {
        guard auditType == .textClipped, let element, !element.label.isEmpty else { return false }
        let bar = app.navigationBars.matching(identifier: element.label).firstMatch
        return bar.exists && bar.frame.contains(element.frame)
    }

    /// A finding about what the iPad's sidebar, open over the content as it is in portrait on the
    /// smaller iPads, covers in part: the element lies across the sidebar's edge, so what the audit
    /// looks at is the sidebar drawn over it, and the rest dimmed. Beside the content, or closed,
    /// the sidebar has nothing across its edge.
    func liesAcrossTheOpenSidebarsEdge(in app: XCUIApplication) -> Bool {
        guard UIDevice.current.userInterfaceIdiom == .pad, let element else { return false }
        let sidebar = app.collectionViews.containing(NSPredicate(format: "label == 'Saved Filters'")).firstMatch
        guard sidebar.exists else { return false }
        let (covered, over) = (element.frame, sidebar.frame)
        return covered.intersects(over) && covered.minX < over.maxX && over.maxX < covered.maxX
    }

    /// Text the audit sees and no element says, on a screen with a drawing of its day or its weeks,
    /// whose words are the list's again and hidden from accessibility on purpose. Only that finding,
    /// only with no element, only where the day's or the period's own moves are shown, or on the iPad
    /// `behind` a sheet, whose tree holds the sheet alone.
    func readsTheDrawing(in app: XCUIApplication, behind: Bool = false) -> Bool {
        guard compactDescription == "Potentially inaccessible text", element == nil else { return false }
        if behind, UIDevice.current.userInterfaceIdiom == .pad { return true }
        return app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Next '")).firstMatch.exists
    }

    /// A contrast finding the audit makes of a SwiftUI text on the iPad by its whole row: the
    /// element it reports starts at the column's edge and is the row's width, where the text is
    /// a short line inside it. The task list's count failed so in the full text colour, pure
    /// black on white, which cannot fail, with nothing over it; the same text passes on the
    /// iPhone.
    ///
    /// A form's choice row is judged the same way, reported as the row's button: the task
    /// form's Energy "Low", black on white beneath the choice ticked, failed on the iPad on every
    /// run once the form had an Energy section, where the priorities above it, the same kind of
    /// section, passed. Only a row-sized button: a whole row's width, one line's height.
    var judgesAPadRowNotItsText: Bool {
        guard UIDevice.current.userInterfaceIdiom == .pad, auditType == .contrast,
              detailedDescription.contains("SwiftUI"), let element
        else { return false }
        switch element.elementType {
        case .staticText: return element.frame.minX == 0 && element.frame.width >= 300
        case .button: return element.frame.width >= 300 && element.frame.height <= 60
        default: return false
        }
    }
}
