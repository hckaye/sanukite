import Foundation

/// What the widget asks the app for. The system hands the address of a widget straight to its own
/// app, so no address scheme is registered and no other app can use these.
enum QuickEntry: String, CaseIterable {
    case note, daily
    var url: URL { URL(string: "app.sanukite.entry://" + rawValue)! }
    init?(url: URL) {
        guard url.scheme == "app.sanukite.entry", let host = url.host() else { return nil }
        self.init(rawValue: host)
    }
}
