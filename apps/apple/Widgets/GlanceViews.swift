import LumennaApp
import SwiftUI
import WidgetKit

/// A widget's face: the core's lines for the moment shown, as many of the widget's parts as fit,
/// in their order. VoiceOver hears the whole glance as one element, the core's `spoken`, with a
/// running timer as its value; only Today's Mark Done buttons and its New Task are elements of
/// their own.
struct GlanceView: View {
    let entry: GlanceTimelineEntry
    let parts: [LumennaApp.GlancePart]
    @Environment(\.widgetFamily) private var family

    var body: some View {
        Group {
            switch family {
            #if os(iOS) || os(watchOS)
            case .accessoryInline:
                // One text alone fits the line, so the emoji goes in it; VoiceOver hears the
                // core's `spoken` instead.
                Text(EmojiMark.before(glance.headline.text, glance.headlineEmoji))
                    .glanceElement(entry)
            case .accessoryCircular:
                circular.glanceElement(entry)
            case .accessoryRectangular:
                VStack(alignment: .leading, spacing: 0) {
                    Headline(entry: entry, compact: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .glanceElement(entry)
            #endif
            #if os(watchOS)
            case .accessoryCorner:
                corner.glanceElement(entry)
            #endif
            default:
                ViewThatFits(in: .vertical) {
                    ForEach(GlanceWidgets.fitting(parts), id: \.self) { shown in
                        Parts(entry: entry, parts: shown)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .containerBackground(for: .widget) { Color.widgetBackground }
        // Tapped anywhere but a button: the app, on Today, the core's launch.
        .widgetURL(LaunchURL.of("today"))
    }

    private var glance: LumennaApp.GlanceEntry { entry.glance }

    #if os(iOS) || os(watchOS)
    /// The timer counting, else the block under way filling, else what is happening now.
    @ViewBuilder private var circular: some View {
        ZStack {
            AccessoryWidgetBackground()
            if let start = entry.timerCounts {
                Text(start, style: .timer)
                    .font(.caption.monospacedDigit())
                    .multilineTextAlignment(.center)
                    .minimumScaleFactor(0.5)
                    .padding(4)
            } else if let block = entry.blockUnderWay {
                ProgressView(timerInterval: block, countsDown: false) {
                    Text(glance.headline.title)
                } currentValueLabel: {
                    Text(glance.headline.title)
                }
                .progressViewStyle(.circular)
            } else {
                Text(EmojiMark.before(glance.headline.title, glance.headlineEmoji))
                    .font(.caption2)
                    .multilineTextAlignment(.center)
                    .lineLimit(3)
                    .minimumScaleFactor(0.6)
                    .padding(4)
            }
        }
    }
    #endif

    #if os(watchOS)
    /// The timer or the block's progress in the corner, the headline along its curve.
    @ViewBuilder private var corner: some View {
        Group {
            if let start = entry.timerCounts {
                Text(start, style: .timer).font(.caption.monospacedDigit()).minimumScaleFactor(0.5)
            } else if let block = entry.blockUnderWay {
                ProgressView(timerInterval: block, countsDown: false).progressViewStyle(.circular)
            } else {
                Image(systemName: "calendar.day.timeline.left")
            }
        }
        .widgetLabel { Text(EmojiMark.before(glance.headline.text, glance.headlineEmoji)) }
    }
    #endif
}

#if os(watchOS)
/// The Timer complication: the task the timer runs on and its count, down to where its planned
/// length runs out or up from its start, or with none running the core's words for that. VoiceOver
/// hears the task, then what is left as Now says it.
struct TimerComplicationView: View {
    let entry: GlanceTimelineEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        face
            .glanceElement(entry, saying: line.title)
            .containerBackground(.clear, for: .widget)
            .widgetURL(LaunchURL.of("today"))
    }

    private var line: LumennaApp.Line { TimerComplication.line(entry) }
    /// The task, its emoji before it, which is drawn and never said.
    private var title: String { EmojiMark.before(line.title, entry.glance.moment.timer?.emoji) }

    @ViewBuilder private var face: some View {
        switch family {
        case .accessoryInline:
            if let counts = entry.timerCounts {
                Text("\(title) \(Text(counts, style: .timer))")
            } else {
                Text(title)
            }
        case .accessoryRectangular:
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(.headline).lineLimit(2).widgetAccentable()
                if let counts = entry.timerCounts {
                    Text(counts, style: .timer).font(.body.monospacedDigit())
                }
                if let countdown = entry.countdown {
                    Text(countdown).font(.caption).foregroundStyle(Color.quietLabel).lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        case .accessoryCorner:
            count.widgetLabel(title)
        default:
            ZStack {
                AccessoryWidgetBackground()
                count.multilineTextAlignment(.center).padding(4)
            }
        }
    }

    /// The count, or a timer drawn where none runs.
    @ViewBuilder private var count: some View {
        if let counts = entry.timerCounts {
            Text(counts, style: .timer).font(.caption.monospacedDigit()).minimumScaleFactor(0.5)
        } else {
            Image(systemName: "timer").font(.title2)
        }
    }
}
#endif

/// The parts of the glance a size shows, each the core's line.
private struct Parts: View {
    let entry: GlanceTimelineEntry
    let parts: [LumennaApp.GlancePart]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(parts, id: \.self) { part in
                switch part {
                case .headline:
                    // Every widget's first part (the core's test), so it speaks for the widget.
                    VStack(alignment: .leading, spacing: 2) { Headline(entry: entry, compact: false) }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .glanceElement(entry)
                case .next:
                    if let next = entry.glance.next {
                        HStack(alignment: .firstTextBaseline, spacing: 4) {
                            EmojiMark(emoji: entry.glance.moment.next?.emoji)
                            Text(next.text).lineLimit(2)
                        }
                        .font(.subheadline)
                        .accessibilityHidden(true)
                    }
                case .allDay:
                    if let allDay = entry.glance.allDay {
                        Text(allDay.text).font(.subheadline).lineLimit(2).accessibilityHidden(true)
                    }
                case .due:
                    Text(entry.glance.due.text)
                        .font(.subheadline)
                        .foregroundStyle(entry.glance.moment.overdue > 0 ? Color.warningLabel : Color.primary)
                        .lineLimit(1)
                        .accessibilityHidden(true)
                case .tasks:
                    Tasks(entry: entry)
                case .energy:
                    Energy(entry: entry)
                case .newTask:
                    NewTask()
                }
            }
        }
    }
}

/// What is happening now: the headline's title and the rest of its line, and the timer
/// counting by itself where one runs.
private struct Headline: View {
    let entry: GlanceTimelineEntry
    let compact: Bool

    var body: some View {
        let headline = entry.glance.headline
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            // The emoji of what the headline names first; the headline speaks the core's
            // `spoken`, which never holds it.
            EmojiMark(emoji: entry.glance.headlineEmoji)
            Text(headline.title)
                .lineLimit(2)
                .widgetAccentable()
        }
        .font(.headline)
        if !headline.detail.isEmpty {
            Text(headline.detail)
                .font(compact ? .caption : .subheadline)
                .foregroundStyle(Color.quietLabel)
                .lineLimit(2)
        }
        if let start = entry.timerCounts {
            Text(start, style: .timer)
                .font(compact ? .body.monospacedDigit() : .title2.monospacedDigit())
                .widgetAccentable()
        }
        // What is left of the sitting's planned length, the core's words, beside the count.
        if let countdown = entry.countdown {
            Text(countdown)
                .font(compact ? .caption : .subheadline)
                .foregroundStyle(Color.quietLabel)
                .lineLimit(1)
        }
    }
}

/// New Task: the core's launch shortcut (`GlanceWidgets.newTask`), a link of its own beside the
/// widget's own tap, which opens the day, opening the app on quick add (`Launches`). One element
/// to VoiceOver, named by the shortcut alone, as each Mark Done is by its own words; drawn small,
/// in the tint that clears contrast on the widget's background, and the last of Today's parts, so
/// the first a smaller size leaves out.
private struct NewTask: View {
    var body: some View {
        #if !os(watchOS)
        if let shortcut = GlanceWidgets.newTask {
            Link(destination: LaunchURL.of(shortcut.id)) {
                Label(shortcut.title, systemImage: "plus")
                    .font(.caption.weight(.semibold))
                    .lineLimit(1)
                    .foregroundStyle(Color.lumennaTint)
                    .widgetAccentable()
            }
            // The link is one element already: its name is the shortcut's alone, not the symbol's.
            .accessibilityLabel(shortcut.title)
        }
        #endif
    }
}

/// How the person said their energy is today, the core's line, beside a link to the day's
/// check-in (the core's `energy-today` launch shortcut), which is its one element to VoiceOver,
/// named by the shortcut and the line; the line itself is in the widget's spoken whole.
private struct Energy: View {
    let entry: GlanceTimelineEntry

    var body: some View {
        #if !os(watchOS)
        if let shortcut = LumennaApp.launchShortcuts().first(where: { $0.id == "energy-today" }) {
            Link(destination: LaunchURL.of(shortcut.id)) {
                HStack(spacing: 6) {
                    Text(entry.glance.energy.text).font(.caption).foregroundStyle(Color.quietLabel).lineLimit(1)
                    Label(shortcut.title, systemImage: Launches.symbol(shortcut.icon))
                        .font(.caption.weight(.semibold))
                        .lineLimit(1)
                        .foregroundStyle(Color.lumennaTint)
                        .widgetAccentable()
                }
            }
            .accessibilityLabel("\(shortcut.title), \(entry.glance.energy.text)")
        }
        #endif
    }
}

/// The tasks due the glance names, each the core's line with the core's Mark Done beside it.
private struct Tasks: View {
    let entry: GlanceTimelineEntry

    var body: some View {
        #if !os(watchOS)
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(zip(entry.glance.moment.tasks, entry.glance.tasks).enumerated()), id: \.offset) { _, pair in
                let (task, line) = pair
                HStack(alignment: .center, spacing: 8) {
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(alignment: .firstTextBaseline, spacing: 4) {
                            EmojiMark(emoji: task.emoji)
                            Text(line.title).lineLimit(1)
                        }
                        .font(.subheadline)
                        if !line.detail.isEmpty {
                            Text(line.detail).font(.caption).foregroundStyle(task.overdue ? Color.warningLabel : Color.quietLabel).lineLimit(1)
                        }
                    }
                    // Its button says which task it marks.
                    .accessibilityHidden(true)
                    Spacer(minLength: 0)
                    MarkDone(entry: entry, task: task, line: line)
                }
            }
        }
        #endif
    }
}

#if !os(watchOS)
/// A task's Mark Done: the core's Complete a Task (`CompleteTaskIntent`), run on the store in the
/// group, or in the Mac's direct download handed to the app (`apps/apple/CLAUDE.md`, "The
/// widgets").
private struct MarkDone: View {
    let entry: GlanceTimelineEntry
    let task: LumennaApp.GlanceTask
    let line: LumennaApp.Line

    var body: some View {
        Button(intent: CompleteTaskIntent(task: TaskEntity(glanced: task))) {
            Text(entry.glance.markDone).font(.caption.weight(.semibold))
        }
        .buttonStyle(.bordered)
        .tint(Color.lumennaTint)
        .accessibilityLabel(GlanceWidgets.markDone(entry.glance, line))
    }
}
#endif

private extension View {
    /// One element for the whole glance, the core's sentence unless it is `saying` less, a running
    /// timer as its value: the core's words for what is left of its planned length where it has
    /// one, else its count.
    @ViewBuilder func glanceElement(_ entry: GlanceTimelineEntry, saying said: String? = nil) -> some View {
        let element = accessibilityElement(children: .ignore).accessibilityLabel(said ?? entry.glance.spoken)
        if let countdown = entry.countdown {
            element.accessibilityValue(countdown)
        } else if let start = entry.timerCounts {
            element.accessibilityValue(Text(start, style: .timer))
        } else {
            element
        }
    }
}

private extension Color {
    /// The system's own background, which the text colours clear contrast on.
    static var widgetBackground: Color {
        #if os(iOS)
        Color(uiColor: .systemBackground)
        #elseif os(macOS)
        Color(nsColor: .windowBackgroundColor)
        #else
        Color.black
        #endif
    }
}
