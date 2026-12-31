import LumennaApp
import SwiftUI

/// The day as a narrow bar on a watch, where no more fits: each block in its colour along the time from
/// the first thing in the day to the last, and where now is. Hidden from VoiceOver, which has the rows.
struct DayBar: View {
    let drawing: LumennaApp.Drawing

    /// From when to when it goes, as shares of the day.
    private var span: (from: CGFloat, to: CGFloat)? {
        let ends = drawing.boxes.flatMap { [CGFloat($0.top), CGFloat($0.top + $0.height)] } + (drawing.now.map { [CGFloat($0.top)] } ?? [])
        guard let from = ends.min(), let to = ends.max(), to > from else { return nil }
        return (from, to)
    }

    var body: some View {
        if let span, drawing.boxes.contains(where: { $0.look == .block }) {
            GeometryReader { place in
                let across = { (share: Float) in (CGFloat(share) - span.from) / (span.to - span.from) * place.size.width }
                ZStack(alignment: .topLeading) {
                    Capsule().fill(Color.quietLabel.opacity(0.25))
                    ForEach(Array(drawing.boxes.filter { $0.look == .block }.enumerated()), id: \.offset) { _, drawn in
                        RoundedRectangle(cornerRadius: 2)
                            .fill((drawn.swatch.map { Color(hex: $0.dark) } ?? .lumennaTint).opacity(drawn.faded ? 0.5 : 1))
                            // What overlaps shares the bar's height, as it does the day's width.
                            .frame(width: max(across(drawn.top + drawn.height) - across(drawn.top) - 1, 2), height: CGFloat(drawn.width) * place.size.height)
                            .offset(x: across(drawn.top), y: CGFloat(drawn.left) * place.size.height)
                    }
                    if let now = drawing.now {
                        Color.warningLabel.frame(width: 2).offset(x: across(now.top) - 1)
                    }
                }
            }
            .frame(height: 14)
            .listRowBackground(Color.clear)
            .accessibilityHidden(true)
        }
    }
}
