import AppKit
import LumennaApp
import SwiftUI

/// One thing to choose: what identifies it to the core, and how it reads.
struct PickerItem {
    var key: String
    var title: String
    var detail: String?
    /// How deep it sits in a tree: shown as indentation, as the Mac's outlines show it, and said
    /// where it changes, which a table does not say of itself.
    var depth = 0
    /// Why it is offered, the core's ("Suggested because …"): a line beneath, and its
    /// description for VoiceOver, never its name.
    var reason: String?
    /// A colour's, drawn before its name.
    var swatch: LumennaApp.Swatch?
}

/// Choosing one of many — a task to wait for, a project to move under, a block to put a task
/// in — as a sheet: a field to narrow the list, the list, and the button that answers.
///
/// A table rather than a menu, because the list can be long; the field narrows it as typed
/// and the arrow keys move through the list without leaving the field, as Spotlight's do.
final class PickerSheet: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    private let titleText: String
    private let items: [PickerItem]
    private var shown: [PickerItem]
    /// The core's words for the level of each item shown, empty where it is the one before's:
    /// counted again as the list narrows.
    private var levels: [String] = []
    private let chosen: (PickerItem) -> Void
    private let cancelled: () -> Void
    /// The default button, named for what it does: the core's ("Move", "Assign").
    private let yes: String
    private let table = NSTableView()
    private let search = NSSearchField()
    private let count = NSTextField(labelWithString: "")

    private init(title: String, items: [PickerItem], yes: String, chosen: @escaping (PickerItem) -> Void, cancelled: @escaping () -> Void) {
        titleText = title
        self.yes = yes
        self.items = items
        shown = items
        self.chosen = chosen
        self.cancelled = cancelled
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    /// Shows the sheet on `window`; `cancelled` hears it closed without a choice. An empty list
    /// says so instead.
    static func present(
        on window: NSWindow, title: String, items: [PickerItem], yes: String,
        chosen: @escaping (PickerItem) -> Void, cancelled: @escaping () -> Void = {}
    ) {
        guard !items.isEmpty else {
            window.showFailure(Wording.nothingToChoose, title: title)
            cancelled()
            return
        }
        let sheet = PickerSheet(title: title, items: items, yes: yes, chosen: chosen, cancelled: cancelled)
        let host = NSWindow(contentViewController: sheet)
        host.title = title
        window.beginSheet(host)
    }

    override func loadView() {
        let heading = NSTextField(labelWithString: titleText)
        heading.font = .preferredFont(forTextStyle: .headline)
        heading.setAccessibilityRole(.staticText)

        search.placeholderString = Wording.narrowTheList
        search.setAccessibilityLabel(LumennaApp.narrow(title: titleText))
        search.delegate = self
        search.sendsSearchStringImmediately = true

        count.textColor = .quietLabel

        let column = NSTableColumn(identifier: .init("item"))
        column.title = titleText
        table.addTableColumn(column)
        table.headerView = nil
        table.dataSource = self
        table.delegate = self
        table.usesAutomaticRowHeights = true
        table.doubleAction = #selector(choose)
        table.target = self
        table.setAccessibilityLabel(titleText)
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder

        let cancel = NSButton(title: Wording.cancel, target: self, action: #selector(cancel))
        cancel.keyEquivalent = "\u{1b}"
        let choose = NSButton(title: yes, target: self, action: #selector(choose))
        choose.keyEquivalent = "\r"
        let buttons = NSStackView(views: [NSView(), cancel, choose])
        buttons.distribution = .fill

        let stack = NSStackView(views: [heading, search, count, scroll, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16)
        for view in [search, scroll, buttons] {
            view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32).isActive = true
        }
        scroll.heightAnchor.constraint(equalToConstant: 280).isActive = true
        stack.widthAnchor.constraint(equalToConstant: 440).isActive = true
        view = stack
        update()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.makeFirstResponder(search)
    }

    private func update() {
        let text = search.stringValue.trimmingCharacters(in: .whitespaces).lowercased()
        shown = text.isEmpty ? items : items.filter {
            $0.title.lowercased().contains(text) || ($0.detail?.lowercased().contains(text) ?? false)
        }
        levels = LumennaApp.levels(depths: shown.map { UInt32($0.depth) })
        count.stringValue = LumennaApp.choiceCount(count: UInt32(shown.count))
        table.reloadData()
        if !shown.isEmpty {
            table.selectRowIndexes([0], byExtendingSelection: false)
        }
    }

    func controlTextDidChange(_ notification: Notification) {
        update()
    }

    /// Up and down in the field move through the list, so narrowing and choosing need no
    /// trip between the two.
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        let row = table.selectedRow
        switch selector {
        case #selector(NSResponder.moveDown(_:)) where row + 1 < shown.count:
            select(row + 1)
        case #selector(NSResponder.moveUp(_:)) where row > 0:
            select(row - 1)
        case #selector(NSResponder.insertNewline(_:)):
            choose()
        case #selector(NSResponder.cancelOperation(_:)):
            cancel()
        default:
            return false
        }
        return true
    }

    private func select(_ row: Int) {
        table.selectRowIndexes([row], byExtendingSelection: false)
        table.scrollRowToVisible(row)
        // The field keeps focus, so say what is now chosen.
        let item = shown[row]
        Announcer.say([line(row), item.reason ?? ""].filter { !$0.isEmpty }.joined(separator: ", "))
    }

    /// The item at `row` as it is said: its name, its detail, and its level where it changes.
    private func line(_ row: Int) -> String {
        let more = AppModel.spoken(detail: shown[row].detail, expanded: nil, level: levels[row].isEmpty ? nil : levels[row])
        return [shown[row].title, more].filter { !$0.isEmpty }.joined(separator: ", ")
    }

    func numberOfRows(in tableView: NSTableView) -> Int { shown.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let item = shown[row]
        let cell = TwoLineCell()
        let lines = [item.detail, item.reason].compactMap { $0 }.filter { !$0.isEmpty }
        cell.show(title: item.title, detail: lines.isEmpty ? nil : lines.joined(separator: "\n"))
        cell.indent = CGFloat(item.depth) * 16
        cell.swatch.swatch = item.swatch
        // All of it as its label: AppKit's table hands on no value of a cell's.
        cell.setAccessibilityLabel(line(row))
        cell.setAccessibilityHelp(item.reason)
        return cell
    }

    @objc private func choose() {
        let row = table.selectedRow
        guard row >= 0, row < shown.count else { return }
        let item = shown[row]
        let chosen = self.chosen
        close { chosen(item) }
    }

    @objc private func cancel() {
        let cancelled = self.cancelled
        close { cancelled() }
    }

    private func close(then: @escaping () -> Void) {
        guard let sheet = view.window, let parent = sheet.sheetParent else { return }
        parent.endSheet(sheet)
        DispatchQueue.main.async(execute: then)
    }
}

/// A title with a quieter line beneath it — the shape of nearly every row in the app.
final class TwoLineCell: NSTableCellView {
    let title = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")
    let swatch = SwatchDot()

    override init(frame: NSRect) {
        super.init(frame: frame)
        title.lineBreakMode = .byWordWrapping
        title.maximumNumberOfLines = 0
        title.cell?.wraps = true
        detail.font = .preferredFont(forTextStyle: .subheadline)
        detail.textColor = .quietLabel
        detail.lineBreakMode = .byWordWrapping
        detail.maximumNumberOfLines = 0
        detail.cell?.wraps = true
        swatch.isHidden = true
        // The colour beside the title, where there is one; hidden, the stack leaves no gap.
        let named = NSStackView(views: [swatch, title])
        named.orientation = .horizontal
        named.alignment = .centerY
        named.spacing = 6
        let stack = NSStackView(views: [named, detail])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 1
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        leading = stack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 2)
        NSLayoutConstraint.activate([
            leading,
            stack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -2),
            stack.topAnchor.constraint(equalTo: topAnchor, constant: 3),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -3),
        ])
        textField = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    private var warning = false
    private var leading: NSLayoutConstraint!

    /// Indentation for a row's depth, for sight: VoiceOver is not told it.
    var indent: CGFloat = 0 {
        didSet { leading.constant = 2 + indent }
    }

    func show(title text: String, detail more: String?, warning: Bool = false) {
        title.stringValue = text
        detail.stringValue = more ?? ""
        detail.isHidden = (more ?? "").isEmpty
        self.warning = warning
        colour()
    }

    /// On a selected row the highlight is the background, so both lines take the colour the
    /// system gives selected text: a quiet grey or red there falls under contrast.
    override var backgroundStyle: NSView.BackgroundStyle {
        didSet { colour() }
    }

    private func colour() {
        if backgroundStyle == .emphasized {
            title.textColor = .alternateSelectedControlTextColor
            detail.textColor = .alternateSelectedControlTextColor
        } else {
            title.textColor = .labelColor
            detail.textColor = warning ? .warningLabel : .quietLabel
        }
    }
}

/// A colour of the core's palette before a name, for sight: a plain view, which VoiceOver does
/// not see, the name and the colour's word being what it says. Light or dark as the view's
/// appearance is.
final class SwatchDot: NSView {
    var swatch: LumennaApp.Swatch? {
        didSet {
            isHidden = swatch == nil
            needsDisplay = true
        }
    }

    override var intrinsicContentSize: NSSize { NSSize(width: 10, height: 10) }

    override func draw(_ dirtyRect: NSRect) {
        guard let swatch else { return }
        let dark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        NSColor(Color(hex: dark ? swatch.dark : swatch.light)).setFill()
        NSBezierPath(ovalIn: bounds).fill()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }
}
