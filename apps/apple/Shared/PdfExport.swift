import CoreText
import ImageIO
import SwiftUI
#if os(macOS)
import AppKit
#endif
import UniformTypeIdentifiers

/// The core looks for fonts itself on a Mac. On iOS it has to be told where the fonts of a text are.
enum SystemFonts {
    static func paths(for text: String, bold: Bool = false, code: Bool = false) -> [String] {
        #if os(iOS)
        guard !text.isEmpty else { return [] }
        var bases = [CTFontCreateUIFontForLanguage(.system, 16, nil)]
        if bold { bases.append(CTFontCreateUIFontForLanguage(.emphasizedSystem, 16, nil)) }
        if code { bases.append(CTFontCreateUIFontForLanguage(.userFixedPitch, 16, nil)) }
        var paths: Set<String> = []
        for letter in Set(text).prefix(4000) {
            let part = String(letter) as CFString
            for base in bases.compactMap({ $0 }) {
                let font = CTFontCreateForString(base, part, CFRange(location: 0, length: CFStringGetLength(part)))
                if let address = CTFontCopyAttribute(font, kCTFontURLAttribute) as? URL { paths.insert(address.path) }
            }
        }
        return paths.sorted()
        #else
        return []
        #endif
    }
}

/// A note as PDF, in a temporary file until the person says where it goes.
struct PdfFile: Identifiable {
    let id = UUID()
    let name: String
    let url: URL
    let pages: Int
    let missing: [String]
    let unknown: String

    private struct Reply: Decodable {
        let pdf: Data
        let name: String
        let pages: Int
        let unknown: String
        let missing: [String]
    }
    private struct Picture: Decodable { let base64: Data }

    /// The core writes the PDF. Pictures that only the system can read are read here.
    static func make(_ core: Core, path: String, text: String?, typography: NoteTypography) throws -> PdfFile {
        var request: [String: Any] = ["path": path]
        if let text { request["text"] = text }
        if !typography.family.isEmpty { request["font"] = typography.family }
        if let code = typography.codeFamily, !code.isEmpty { request["codeFont"] = code }
        if ["US", "CA", "MX"].contains(Locale.current.region?.identifier ?? "") { request["paper"] = "letter" }
        let fonts = SystemFonts.paths(for: (text ?? "") + "Aa0•…、。あア漢", bold: true, code: true)
        if !fonts.isEmpty { request["fonts"] = fonts }
        var reply = try core.decoded(Reply.self, "exportPdf", request)
        let pictures = reply.missing.compactMap { target -> [String: String]? in
            guard let found = try? core.decoded(Picture.self, "image", ["path": target]),
                  let png = png(found.base64) else { return nil }
            return ["target": target, "base64": png.base64EncodedString()]
        }
        // The letters of an embedded note are known only now.
        let more = SystemFonts.paths(for: reply.unknown, bold: true, code: true).filter { !fonts.contains($0) }
        if !pictures.isEmpty || !more.isEmpty {
            request["pictures"] = pictures
            request["fonts"] = fonts + more
            reply = try core.decoded(Reply.self, "exportPdf", request)
        }
        // Only the last one is kept, in a folder that no other file of the app is in.
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("pdf", isDirectory: true)
        try? FileManager.default.removeItem(at: folder)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(reply.name)
        try reply.pdf.write(to: url)
        return PdfFile(name: reply.name, url: url, pages: reply.pages, missing: reply.missing, unknown: reply.unknown)
    }

    /// A picture as PNG, upright and as large as a page needs it.
    static func png(_ data: Data) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), let image = upright(source, side: 2400) else { return nil }
        return png(image)
    }
    /// The same in its own size. It becomes smaller only where the file would have more bytes than the limit.
    static func png(_ data: Data, within limit: Int) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        var side: Int?
        while true {
            guard let image = upright(source, side: side), let result = png(image) else { return nil }
            let longest = max(image.width, image.height)
            if result.count <= limit || longest < 2 { return result }
            // The bytes go with the number of the points.
            let share = (Double(limit) / Double(result.count)).squareRoot() * 0.95
            side = max(1, min(longest - 1, Int(Double(longest) * share)))
        }
    }
    /// The first picture of a file. Without a side it keeps its size.
    private static func upright(_ source: CGImageSource, side: Int?) -> CGImage? {
        var options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true
        ]
        if let side { options[kCGImageSourceThumbnailMaxPixelSize] = side }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
    private static func png(_ image: CGImage) -> Data? {
        let result = NSMutableData()
        guard let target = CGImageDestinationCreateWithData(result, UTType.png.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(target, image, nil)
        return CGImageDestinationFinalize(target) ? result as Data : nil
    }
}

#if os(iOS)
private struct PdfDocument: FileDocument {
    static let readableContentTypes = [UTType.pdf]
    let url: URL
    init(_ url: URL) { self.url = url }
    init(configuration: ReadConfiguration) throws { throw CocoaError(.featureUnsupported) }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { try FileWrapper(url: url) }
}
#endif

/// Asks where a finished PDF goes: a file, or another app such as mail or a printer.
struct PdfReady: View {
    @ObservedObject var desk: Desk
    let pdf: PdfFile
    @State private var saving = false

    var body: some View {
        Form {
            Section {
                Label(pdf.name, systemImage: "doc.richtext").lineLimit(2)
                Text(tr("Pages: {0}", pdf.pages)).foregroundStyle(.muted)
                if !pdf.missing.isEmpty { Text(tr("Not in the PDF: {0}", pdf.missing.joined(separator: ", "))) }
                if !pdf.unknown.isEmpty { Text(tr("No font on this device has some of the characters.")) }
            }
            Section {
                #if os(macOS)
                Button(tr("Save"), action: save).keyboardShortcut(.defaultAction)
                #else
                Button(tr("Save")) { saving = true }
                    .fileExporter(isPresented: $saving, document: PdfDocument(pdf.url), contentType: .pdf,
                                  defaultFilename: pdf.name) { result in
                        switch result {
                        case .success: desk.closePanel()
                        case .failure(let error): desk.problem = error.localizedDescription
                        }
                    }
                #endif
                ShareLink(item: pdf.url) { Text(tr("Share")) }
            }
        }.formStyle(.grouped)
    }

    #if os(macOS)
    private func save() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        panel.nameFieldStringValue = pdf.name
        panel.begin { answer in
            guard answer == .OK, let url = panel.url else { return }
            do {
                try Data(contentsOf: pdf.url).write(to: url, options: .atomic)
                desk.closePanel()
            } catch { desk.problem = error.localizedDescription }
        }
    }
    #endif
}
