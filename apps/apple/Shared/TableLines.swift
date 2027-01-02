import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

extension NSAttributedString.Key {
    /// The lines around the cells of a row that lie behind its words.
    static let tableRow = NSAttributedString.Key("app.sanukite.tableRow")
}

/// The thin lines around the cells of one row, and the ground of the heading. Each row draws the line above it, and the
/// last one also the line below.
final class RowLines: NSObject {
    /// The room above the words of a row, and below them.
    static let margin: CGFloat = 6
    /// The left edges of the columns, and the right edge of the last one.
    let edges: [CGFloat]
    let heading, last: Bool
    init(_ widths: [CGFloat], heading: Bool, last: Bool) {
        var edges: [CGFloat] = [0]
        for width in widths { edges.append(edges[edges.count - 1] + width) }
        self.edges = edges
        self.heading = heading
        self.last = last
    }
    var width: CGFloat { edges[edges.count - 1] + 1 }

    func draw(in area: CGRect, _ context: CGContext) {
        // Each edge lies on whole points of the screen, and is the same for the two rows that it belongs to.
        func fill(_ color: NoteColor, _ rect: CGRect) {
            let place = context.convertToDeviceSpace(rect)
            let left = place.minX.rounded(), top = place.minY.rounded()
            let size = CGSize(width: max(1, place.maxX.rounded() - left), height: max(1, place.maxY.rounded() - top))
            context.setFillColor(color.cgColor)
            context.fill(context.convertToUserSpace(CGRect(origin: CGPoint(x: left, y: top), size: size)))
        }
        if heading { fill(Look.panel, CGRect(x: area.minX, y: area.minY, width: width, height: area.height)) }
        fill(Look.rule, CGRect(x: area.minX, y: area.minY, width: width, height: 1))
        if last { fill(Look.rule, CGRect(x: area.minX, y: area.maxY, width: width, height: 1)) }
        // They go on into the line below, which can begin a hair further down.
        for edge in edges { fill(Look.rule, CGRect(x: area.minX + edge, y: area.minY, width: 1, height: area.height + 1)) }
    }
}

extension BlockFragment {
    /// The place of the row, from the corner of the fragment. The layout gives a line its room on one side of the words,
    /// and the row takes half of it on each side.
    var rowArea: CGRect? {
        guard let row, let line = textLineFragments.first else { return nil }
        let bounds = line.typographicBounds, above = bounds.minY + line.glyphOrigin.y - rowAscent
        let shift = above > RowLines.margin ? RowLines.margin : -RowLines.margin
        return CGRect(x: bounds.minX, y: shift, width: row.width, height: layoutFragmentFrame.height)
    }
}

extension NSTextLayoutManager {
    /// The fragment at a height of the text. A row of a table reaches a little beyond its own.
    func fragment(at height: CGFloat) -> NSTextLayoutFragment? {
        for step in [0, -RowLines.margin, RowLines.margin] where height + step >= 0 {
            guard let found = textLayoutFragment(for: CGPoint(x: 0, y: height + step)) as? BlockFragment, let area = found.rowArea else { continue }
            let inside = height - found.layoutFragmentFrame.minY
            if area.minY <= inside, inside < area.maxY { return found }
        }
        return textLayoutFragment(for: CGPoint(x: 0, y: height))
    }
}
