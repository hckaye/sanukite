import ImageIO
import SwiftUI

/// A picture of the vault, small enough for the page and turned as it was taken.
final class NotePicture: NSObject {
    enum State { case drawn(NotePicture), unreadable }
    static let types: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif", "svg"]
    /// The largest place on a page, the same on every client.
    static let widest: CGFloat = 720, tallest: CGFloat = 480
    private static let zoom: CGFloat = 2

    let image: NoteImage
    let size: CGSize
    private let room: CGFloat
    private let whole: Bool
    init(image: NoteImage, size: CGSize, room: CGFloat, whole: Bool) {
        self.image = image
        self.size = size
        self.room = room
        self.whole = whole
    }
    /// A wider page shows more of a picture that was made smaller for the width.
    func fits(_ room: CGFloat) -> Bool { whole || room <= self.room }

    /// An exact width comes from the note, and also makes a small picture larger.
    @MainActor func attachment(in room: CGFloat, exact: Bool, label: String) -> NSTextAttachment {
        let whole = room / max(size.width, 1), scale = exact ? whole : min(1, whole)
        let result = NSTextAttachment()
        #if os(iOS)
        result.image = image
        result.isAccessibilityElement = true
        result.accessibilityTraits = .image
        result.accessibilityLabel = label
        #else
        // The same picture can have another name in another place.
        let shown = image.copy() as? NSImage ?? image
        shown.accessibilityDescription = label
        result.image = shown
        #endif
        result.bounds = CGRect(x: 0, y: 0, width: size.width * scale, height: size.height * scale)
        return result
    }

    /// Never decodes more dots than the page shows.
    static func decode(_ data: Data, room: CGFloat) -> NotePicture? {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let facts = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = (facts[kCGImagePropertyPixelWidth] as? NSNumber)?.doubleValue,
              let height = (facts[kCGImagePropertyPixelHeight] as? NSNumber)?.doubleValue,
              width >= 1, height >= 1, width * height <= 200_000_000 else { return nil }
        // From the fifth orientation on, the photo lies on its side.
        let turned = ((facts[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1) > 4
        let natural = turned ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
        let whole = min(1, tallest / natural.height)
        let fit = min(whole, room / natural.width)
        let size = CGSize(width: max(1, (natural.width * fit).rounded()), height: max(1, (natural.height * fit).rounded()))
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: Int((max(size.width, size.height) * zoom).rounded(.up))
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        #if os(iOS)
        let shown = UIImage(cgImage: image, scale: CGFloat(image.width) / size.width, orientation: .up)
        #else
        let shown = NSImage(cgImage: image, size: size)
        #endif
        return NotePicture(image: shown, size: size, room: room, whole: fit == whole)
    }
}

/// The pictures of the open note by their target. The page asks for those on the screen, and is
/// drawn again when they are ready. Nothing is loaded from the web.
@MainActor final class PictureBook {
    private struct Wish: Equatable { let target: String, room: CGFloat }
    private struct Reply: Decodable { let base64: Data }
    var changed: () -> Void = {}
    private var known: [String: NotePicture.State] = [:]
    private var wishes: [Wish] = []
    private var task: Task<Void, Never>?

    func picture(_ target: String, room: CGFloat, core: Core) -> NotePicture.State? {
        let found = known[target]
        switch found {
        case .unreadable: return found
        case .drawn(let picture) where picture.fits(room): return found
        default: break
        }
        let wish = Wish(target: target, room: room)
        if !wishes.contains(wish) { wishes.append(wish) }
        if task == nil { task = Task { [weak self] in await self?.load(core) } }
        // The smaller one stays until the other is there.
        return found
    }
    /// Another note is on the page, or its files may have changed.
    func forget() {
        task?.cancel()
        task = nil
        wishes = []
        known = [:]
    }
    /// A file that was missing can be there after the vault was read again.
    func retry() {
        let missing = known.filter { if case .unreadable = $0.value { return true } else { return false } }
        guard !missing.isEmpty else { return }
        for target in missing.keys { known[target] = nil }
        changed()
    }

    private func load(_ core: Core) async {
        // The rest of the page adds its pictures first.
        await Task.yield()
        var drawn = ContinuousClock.now
        while !Task.isCancelled, let wish = wishes.first {
            // The same picture can stand on the page in two widths. The larger one serves both.
            if case .drawn(let picture) = known[wish.target], picture.fits(wish.room) {
                wishes.removeFirst()
                continue
            }
            let picture = await Task.detached(priority: .userInitiated) { () -> NotePicture? in
                guard let file = try? core.decoded(Reply.self, "image", ["path": wish.target]) else { return nil }
                return NotePicture.decode(file.base64, room: wish.room)
            }.value
            guard !Task.isCancelled else { return }
            wishes.removeAll { $0 == wish }
            known[wish.target] = picture.map { .drawn($0) } ?? .unreadable
            // Not after every picture, since each time the whole page is laid out again.
            if !wishes.isEmpty, drawn.duration(to: .now) > .milliseconds(300) {
                drawn = .now
                changed()
            }
        }
        guard !Task.isCancelled else { return }
        task = nil
        changed()
    }
}

/// A picture in the size it has on its line, with what a screen reader says for it.
final class PlacedPicture: NSObject {
    let picture: NotePicture
    let label: String
    let attachment: NSTextAttachment
    @MainActor init(_ picture: NotePicture, room: CGFloat, exact: Bool, label: String) {
        self.picture = picture
        self.label = label
        attachment = picture.attachment(in: room, exact: exact, label: label)
        super.init()
    }
}

extension NSAttributedString.Key {
    /// The picture to draw in place of one character of the source.
    static let picture = NSAttributedString.Key("app.sanukite.picture")
}

extension Markdown {
    var hasPictures: Bool { links.contains { Self.isPicture($0.target) } }
    private static func isPicture(_ target: String) -> Bool { NotePicture.types.contains(attachmentType(target) ?? "") }
    /// The first pictures of the page, outside its tables.
    func pictures(in text: NSString) -> [NoteLink] {
        Array(links.lazy.filter { link in
            link.end <= text.length && link.end - link.start > 4 && text.character(at: link.start) == 33
                && Self.isPicture(link.target) && !tables.contains { $0.start <= link.start && link.start < $0.end }
        }.prefix(60))
    }
    /// A number behind the bar of a picture is its width, as other programs write it: `200` or `200x100`.
    private static func width(_ words: Substring) -> CGFloat? {
        let sizes = words.split(separator: "x", omittingEmptySubsequences: false)
        guard sizes.count <= 2, let first = sizes.first, let width = Int(first), width > 0,
              sizes.allSatisfy({ size in size.allSatisfy { $0.isASCII && $0.isNumber } }) else { return nil }
        return CGFloat(width)
    }
    static func pictureWidth(_ raw: NSString) -> CGFloat? {
        guard raw.hasPrefix("![["), raw.hasSuffix("]]") else { return nil }
        let parts = raw.substring(with: NSRange(location: 3, length: raw.length - 5)).split(separator: "|").dropFirst()
        return parts.lazy.compactMap { width($0) }.first
    }
    /// Where the source of a picture names its file, without the folders, and the words for it.
    static func pictureName(_ raw: NSString) -> (file: NSRange, label: String) {
        let whole = NSRange(location: 0, length: raw.length)
        let wiki = raw.hasPrefix("![[")
        let open = wiki ? NSRange(location: 1, length: 2) : raw.range(of: "](", options: .backwards)
        guard open.location != NSNotFound else { return (whole, raw as String) }
        var start = NSMaxRange(open)
        while start < raw.length, [32, 60].contains(raw.character(at: start)) { start += 1 }
        let ends = CharacterSet(charactersIn: wiki ? "|#]" : "#>)\"")
        let rest = NSRange(location: start, length: raw.length - start)
        let stop = raw.rangeOfCharacter(from: ends, range: rest).location
        let path = NSRange(location: start, length: (stop == NSNotFound ? raw.length : stop) - start)
        let slash = raw.range(of: "/", options: .backwards, range: path)
        let from = slash.location == NSNotFound ? path.location : NSMaxRange(slash)
        let file = NSRange(location: from, length: NSMaxRange(path) - from)
        var words = wiki ? "" : raw.substring(with: NSRange(location: 2, length: max(0, open.location - 2)))
        if wiki, stop != NSNotFound, raw.character(at: stop) == 124 {
            words = raw.substring(from: stop + 1).replacingOccurrences(of: "]]", with: "")
                .split(separator: "|").filter { width($0) == nil }.joined(separator: " ")
        }
        words = words.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = raw.substring(with: file).trimmingCharacters(in: .whitespaces)
        return (file, words.isEmpty ? name.removingPercentEncoding ?? name : words)
    }
}

extension ReadingLayout {
    /// The picture takes the place of the first character. One that cannot be read leaves its name.
    static func draw(_ link: NoteLink, _ state: NotePicture.State, to storage: NSTextStorage,
                     room: CGFloat, exact: Bool, clear: [NSAttributedString.Key: Any], name: [NSAttributedString.Key: Any]) {
        let text = storage.mutableString
        let whole = NSRange(location: link.start, length: link.end - link.start)
        let (file, label) = Markdown.pictureName(text.substring(with: whole) as NSString)
        storage.addAttributes(clear, range: whole)
        guard case .drawn(let picture) = state else {
            storage.addAttributes(name, range: NSRange(location: whole.location + file.location, length: file.length))
            return
        }
        storage.addAttribute(.picture, value: PlacedPicture(picture, room: room, exact: exact, label: label),
                             range: NSRange(location: whole.location, length: 1))
    }
}

extension Desk {
    /// The book of the open vault for a link of its page.
    func picture(_ link: NoteLink, room: CGFloat) -> NotePicture.State? {
        pictures.picture(link.target, room: room, core: core)
    }
}
