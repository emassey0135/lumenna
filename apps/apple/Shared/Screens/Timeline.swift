import LumennaApp
import SwiftUI

// What the core drew of the day, or of a week, a month, a quarter or a year (`ViewModel.drawing`),
// with the list of the same rows. Where everything goes is the core's, as shares of the space; this
// only puts it there. It is a second way to see the list and never to reach it, so VoiceOver and the
// keyboard never find it: they have the list.

/// What the list a drawing is with does for it.
struct TimelineRows {
    /// Takes the row in hand, focus with it.
    let hold: (String) -> Void
    /// What Return does on the row.
    let open: (String) -> Void
    /// The row's actions, and running one.
    let offered: (String) -> [LumennaApp.Offered]
    let run: (LumennaApp.Offered, String) -> Void
}

/// A list with its drawing: beside it where there is room, over it where there is not, and by itself
/// where there is none to show.
struct WithTimeline<Listing: View>: View {
    let app: AppModel
    let drawing: LumennaApp.Drawing?
    let rows: TimelineRows
    @ViewBuilder let list: () -> Listing
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var size = CGSize.zero

    /// Whether it goes beside the list: a week's columns need more room than a day.
    private var beside: Bool { size.width >= (drawing?.columns.isEmpty == false ? 820 : 560) }

    /// What is drawn. On a screen explored by touch it would be a part that says nothing, and over a list
    /// with the largest text it would leave the list no room.
    private var shown: LumennaApp.Drawing? {
        guard let drawing else { return nil }
        #if os(iOS)
        if voiceOver, !drawing.overTouchReader { return nil }
        #endif
        let fits = beside || (size.height >= 300 && !textSize.isAccessibilitySize)
        return fits || drawing.overTouchReader ? drawing : nil
    }

    var body: some View {
        let layout = beside ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
        layout {
            if let shown, !beside {
                Timeline(app: app, drawing: shown, rows: rows).frame(height: size.height * 0.45)
                Divider()
            }
            list()
            if let shown, beside {
                Divider()
                Timeline(app: app, drawing: shown, rows: rows).frame(width: size.width * (shown.columns.isEmpty ? 0.5 : 0.65))
            }
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
    }
}

/// The drawing itself.
private struct Timeline: View {
    let app: AppModel
    let drawing: LumennaApp.Drawing
    let rows: TimelineRows
    /// A line of the small text everything here is written in.
    #if os(macOS)
    private let line: CGFloat = 15
    #else
    @ScaledMetric(relativeTo: .caption) private var line: CGFloat = 17
    #endif
    /// How wide its marks are, the widest of them.
    @State private var margin: CGFloat = 0
    /// How tall what scrolls is given.
    @State private var viewport: CGFloat = 0
    /// The box being dragged, by its place, drawn in place of itself.
    @State private var ghost: (at: Int, drawn: LumennaApp.DrawnBox)?
    /// How far down what scrolls is, and where the drag under way took hold of it.
    @State private var scrolled: CGFloat = 0
    @State private var grabbed: CGFloat = 0
    /// Whether the drag under way was given up with Escape.
    @State private var givenUp = false
    /// Whether a drag is under way, which the system ends however the drag does.
    @GestureState private var dragging = false
    @State private var escape: Any?

    private var height: CGFloat { max(viewport, CGFloat(drawing.lines) * line) }

    var body: some View {
        VStack(spacing: 0) {
            head
            ScrollViewReader { scroller in
                ScrollView(.vertical) {
                    HStack(alignment: .top, spacing: 0) {
                        marks
                        space { scroll(scroller, near: $0) }
                    }
                    .frame(height: height)
                    // What it is scrolled to: where it opens, and each step of a drag near an edge.
                    .background(alignment: .top) {
                        ZStack(alignment: .top) {
                            VStack(spacing: 0) {
                                Color.clear.frame(height: CGFloat(drawing.openAt) * height)
                                Color.clear.frame(height: 1).id("open")
                            }
                            VStack(spacing: 0) {
                                ForEach(0..<Self.steps, id: \.self) { Color.clear.frame(height: height / CGFloat(Self.steps)).id($0) }
                            }
                        }
                    }
                    .onGeometryChange(for: CGFloat.self) { -$0.frame(in: .named("viewport")).minY } action: { scrolled = $0 }
                }
                .coordinateSpace(.named("viewport"))
                .scrollDisabled(ghost != nil)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { viewport = $0 }
                // Another day, or the first, opens where the core says; else it stays as it was scrolled.
                .onChange(of: drawing.shows, initial: true) { _, _ in
                    DispatchQueue.main.async { scroller.scrollTo("open", anchor: .top) }
                }
            }
        }
        .font(small)
        // One thing first, then hidden: of a hidden scroll view macOS leaves the window's parts and their
        // parents at odds, as Apple's audit finds.
        .accessibilityElement(children: .ignore)
        .accessibilityHidden(true)
    }

    private var small: Font {
        #if os(macOS)
        .subheadline
        #else
        .caption
        #endif
    }

    /// The columns' titles, and what has no time of day: they stay as the rest scrolls.
    @ViewBuilder private var head: some View {
        if !drawing.columns.isEmpty || drawing.bannerLines > 0 {
            HStack(spacing: 0) {
                Color.clear.frame(width: margin)
                VStack(spacing: 0) {
                    if !drawing.columns.isEmpty {
                        HStack(spacing: 0) {
                            ForEach(Array(drawing.columns.enumerated()), id: \.offset) { _, column in
                                Text(column.title)
                                    .fontWeight(column.today ? .bold : .regular)
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.6)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 3)
                                    .contentShape(Rectangle())
                                    .modifier(Held(held: column.held))
                                    .modifier(StandsFor(key: column.key, inHand: column.held, rows: rows))
                            }
                        }
                    }
                    if drawing.bannerLines > 0 {
                        GeometryReader { place in
                            ForEach(Array(drawing.banner.enumerated()), id: \.offset) { _, drawn in
                                box(drawn).modifier(Placed(drawn: drawn, size: place.size)).modifier(StandsFor(key: drawn.key, inHand: drawn.taken, rows: rows))
                            }
                        }
                        .frame(height: CGFloat(drawing.bannerLines) * line * 1.3)
                    }
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            Divider()
        }
    }

    /// The hours, or a month's week numbers.
    private var marks: some View {
        ZStack(alignment: .topTrailing) {
            // The widest of them is as wide as it is.
            ForEach(Array(drawing.marks.enumerated()), id: \.offset) { _, mark in
                Text(mark.title).fixedSize().hidden()
            }
            ForEach(Array(drawing.marks.enumerated()), id: \.offset) { _, mark in
                Text(mark.title)
                    .fixedSize()
                    .foregroundStyle(Color.quietLabel)
                    .offset(y: CGFloat(mark.top) * height - (mark.line ? line / 2 : -2))
            }
        }
        .padding(.horizontal, drawing.marks.isEmpty ? 0 : 6)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { margin = $0 }
    }

    private static let steps = 96

    /// Scrolls on a step where `y`, a place in what scrolls, is by an edge of what shows of it.
    private func scroll(_ scroller: ScrollViewProxy, near y: CGFloat) {
        let step = height / CGFloat(Self.steps)
        if y > scrolled + viewport - 24 {
            scroller.scrollTo(min(Int((scrolled + viewport) / step + 0.5), Self.steps - 1), anchor: .bottom)
        } else if y < scrolled + 24 {
            scroller.scrollTo(max(Int(scrolled / step - 0.5), 0), anchor: .top)
        }
    }

    private func space(near: @escaping (CGFloat) -> Void) -> some View {
        GeometryReader { place in
            let size = place.size
            ZStack(alignment: .topLeading) {
                Color.clear
                ForEach(Array(drawing.marks.filter(\.line).enumerated()), id: \.offset) { _, mark in
                    Self.edge.frame(height: 1).offset(y: CGFloat(mark.top) * size.height)
                }
                ForEach(Array(drawing.columns.dropFirst().enumerated()), id: \.offset) { _, column in
                    Self.edge.frame(width: 1).offset(x: CGFloat(column.left) * size.width)
                }
                ForEach(Array(drawing.boxes.enumerated()), id: \.offset) { at, given in
                    let dragged = ghost?.at == at
                    let drawn = dragged ? ghost?.drawn ?? given : given
                    box(drawn)
                        .overlay(alignment: .bottom) {
                            if given.stretches { handle(at, given, size, near) }
                        }
                        .modifier(Placed(drawn: drawn, size: size))
                        .shadow(radius: dragged ? 4 : 0)
                        .zIndex(dragged ? 1 : 0)
                        .modifier(StandsFor(key: given.key, inHand: given.taken, rows: rows))
                        // Before the scrolling, which on iOS 17 took the drag of a block in hand for its own.
                        .highPriorityGesture(drag(at, given, size, near), including: given.moves && Self.drags(given) ? .all : .subviews)
                }
                if let now = drawing.now {
                    Color.warningLabel
                        .frame(width: CGFloat(now.width) * size.width, height: 2)
                        .offset(x: CGFloat(now.left) * size.width, y: CGFloat(now.top) * size.height - 1)
                        .zIndex(2)
                        .allowsHitTesting(false)
                }
            }
            .coordinateSpace(.named("space"))
            // One the system took over, or that went with its screen, ends without being let go of.
            .onChange(of: dragging) { _, still in if !still { letGo() } }
            .onDisappear(perform: letGo)
        }
    }

    private static let edge = Color.quietLabel.opacity(0.3)

    private func box(_ drawn: LumennaApp.DrawnBox) -> some View {
        BoxView(drawn: drawn)
    }

    /// Whether `drawn` is dragged by what points here: a mouse drags any block, a finger only the one in
    /// hand, or it could not scroll over the rest.
    private static func drags(_ drawn: LumennaApp.DrawnBox) -> Bool {
        #if os(macOS)
        true
        #else
        drawn.taken
        #endif
    }

    /// How tall a block's end is, which is taken to make it longer or shorter.
    private static func end(of drawn: LumennaApp.DrawnBox, _ size: CGSize) -> CGFloat {
        #if os(macOS)
        let tall: CGFloat = 6
        #else
        let tall: CGFloat = 16
        #endif
        return min(tall, CGFloat(drawn.height) * size.height / 3)
    }

    /// A block's end, dragged by itself only where the block cannot be: else the block's own drag tells.
    private func handle(_ at: Int, _ drawn: LumennaApp.DrawnBox, _ size: CGSize, _ near: @escaping (CGFloat) -> Void) -> some View {
        Color.clear
            .frame(height: Self.end(of: drawn, size))
            .contentShape(Rectangle())
            .highPriorityGesture(drag(at, drawn, size, near), including: !drawn.moves && Self.drags(drawn) ? .all : .none)
            #if os(macOS)
            .onHover { over in if over { NSCursor.resizeUpDown.push() } else { NSCursor.pop() } }
            #endif
    }

    /// What was taken hold of at `y`: the end, or the whole.
    private static func grip(of drawn: LumennaApp.DrawnBox, at y: CGFloat, _ size: CGSize) -> LumennaApp.Grip {
        drawn.stretches && y >= CGFloat(drawn.top + drawn.height) * size.height - end(of: drawn, size) ? .end : .whole
    }

    private func drag(_ at: Int, _ given: LumennaApp.DrawnBox, _ size: CGSize, _ near: @escaping (CGFloat) -> Void) -> some Gesture {
        DragGesture(minimumDistance: 4, coordinateSpace: .named("space"))
            .updating($dragging) { _, dragging, _ in dragging = true }
            .onChanged { moved in
                guard !givenUp else { return }
                if ghost == nil {
                    grabbed = moved.startLocation.y
                    watchForEscape()
                }
                ghost = (at, self.moved(given, moved, size))
                near(moved.location.y)
            }
            .onEnded { moved in
                let left = givenUp
                let drawn = self.moved(given, moved, size)
                let grip = Self.grip(of: given, at: moved.startLocation.y, size)
                letGo()
                guard !left else { return }
                guard let block = drawn.block else { return }
                app.send(.moveBlock(block: block, grip: grip, start: drawn.start, end: drawn.end))
            }
    }

    private func moved(_ given: LumennaApp.DrawnBox, _ moved: DragGesture.Value, _ size: CGSize) -> LumennaApp.DrawnBox {
        LumennaApp.dragged(drawn: given, grip: Self.grip(of: given, at: moved.startLocation.y, size), by: Float((moved.location.y - grabbed) / max(size.height, 1)), twelveHour: drawing.twelveHour)
    }

    /// Escape puts a block being dragged back, as it does everywhere on a Mac.
    private func watchForEscape() {
        #if os(macOS)
        escape = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.keyCode == 53 else { return event }
            givenUp = true
            ghost = nil
            return nil
        }
        #endif
    }

    private func letGo() {
        #if os(macOS)
        if let escape { NSEvent.removeMonitor(escape) }
        escape = nil
        #endif
        ghost = nil
        givenUp = false
    }
}

/// Where a box goes.
private struct Placed: ViewModifier {
    let drawn: LumennaApp.DrawnBox
    let size: CGSize

    func body(content: Content) -> some View {
        content
            .frame(width: max(CGFloat(drawn.width) * size.width, 0), height: max(CGFloat(drawn.height) * size.height, 0), alignment: .topLeading)
            .offset(x: CGFloat(drawn.left) * size.width, y: CGFloat(drawn.top) * size.height)
    }
}

/// What stands for the row in hand is ringed.
private struct Held: ViewModifier {
    let held: Bool

    func body(content: Content) -> some View {
        content.overlay {
            if held { RoundedRectangle(cornerRadius: 4).strokeBorder(Color.lumennaTint, lineWidth: 3) }
        }
    }
}

/// What a press on what stands for a row does: takes it in hand, and opens it once it is, or with a
/// double click; its menu is the row's own actions.
private struct StandsFor: ViewModifier {
    let key: String
    let inHand: Bool
    let rows: TimelineRows

    func body(content: Content) -> some View {
        if key.isEmpty {
            content
        } else {
            content
                #if os(macOS)
                .onTapGesture { rows.hold(key) }
                .simultaneousGesture(TapGesture(count: 2).onEnded { rows.open(key) })
                #else
                .onTapGesture { inHand ? rows.open(key) : rows.hold(key) }
                #endif
                .contextMenu {
                    ForEach(rows.offered(key), id: \.self) { action in
                        Button(action.named, role: action.destructive ? .destructive : nil) { rows.run(action, key) }
                    }
                }
        }
    }
}

/// One box: a block filled lightly in its colour with a bar of it at the start, the way there faint, a
/// day or a month of a grid by its edges.
private struct BoxView: View {
    let drawn: LumennaApp.DrawnBox
    @Environment(\.colorScheme) private var scheme

    private var colour: Color {
        drawn.swatch.map { Color(hex: scheme == .dark ? $0.dark : $0.light) } ?? .quietLabel
    }

    var body: some View {
        words
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background { ground }
            .clipped()
            .contentShape(Rectangle())
            .modifier(Held(held: drawn.held))
    }

    @ViewBuilder private var ground: some View {
        switch drawn.look {
        case .block:
            HStack(spacing: 0) {
                colour.frame(width: 4)
                colour.opacity(drawn.faded ? 0.1 : 0.22)
            }
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .padding(0.5)
        case .travel:
            HStack(spacing: 0) {
                colour.opacity(0.5).frame(width: 2)
                Spacer(minLength: 0)
            }
        case .cell:
            Rectangle().strokeBorder(Color.quietLabel.opacity(drawn.today ? 1 : 0.3), lineWidth: drawn.today ? 2 : 0.5)
        case .free, .task: Color.clear
        }
    }

    @ViewBuilder private var words: some View {
        if drawn.look != .free, drawn.look != .travel {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 3) {
                    EmojiMark(emoji: drawn.emoji)
                    Text(drawn.title).fontWeight(drawn.look == .task ? .regular : .semibold)
                }
                .lineLimit(1)
                if !drawn.detail.isEmpty { Text(drawn.detail).lineLimit(1) }
                ForEach(Array(drawn.lines.enumerated()), id: \.offset) { _, line in
                    HStack(spacing: 3) {
                        if let swatch = line.swatch {
                            Circle().fill(Color(hex: scheme == .dark ? swatch.dark : swatch.light)).frame(width: 6, height: 6)
                        }
                        EmojiMark(emoji: line.emoji)
                        Text(line.text)
                    }
                    .lineLimit(1)
                }
            }
            // What does not fit is cut off, never squeezed.
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(drawn.faded ? Color.quietLabel : Color.primary)
            .padding(.leading, drawn.look == .block ? 8 : 4)
            .padding(.trailing, 2)
            .padding(.top, 1)
        }
    }
}
