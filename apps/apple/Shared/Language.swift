import Foundation

enum AppLanguage: String, CaseIterable {
    case system, en, ja

    static let key = "interfaceLanguage"
    private static let languageOverride = ProcessInfo.processInfo.environment["SANUKITE_LANGUAGE"]

    static var current: AppLanguage {
        let setting = languageOverride ?? UserDefaults.standard.string(forKey: key) ?? ""
        if let selected = AppLanguage(rawValue: setting), selected != .system { return selected }
        return Locale.preferredLanguages.first?.hasPrefix("ja") == true ? .ja : .en
    }

    var title: String {
        switch self {
        case .system: return tr("System Default")
        case .en: return "English"
        case .ja: return "日本語"
        }
    }

    // The same bridge supplies strings for the main app and new windows. No
    // folder, account, or network connection is needed to display the first menu.
    static let japanese: [String: String] = {
        let result = call(request: #"{"op":"messages","platform":"apple","language":"ja"}"#)
        guard let response = try? JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any],
              let messages = response["data"] as? [String: String] else { return [:] }
        return messages
    }()
}

func tr(_ message: String, _ arguments: CustomStringConvertible...) -> String {
    let template = AppLanguage.current == .ja ? AppLanguage.japanese[message] ?? message : message
    guard !arguments.isEmpty else { return template }
    // Insert values only once, even when a filename itself contains "{0}".
    var remaining = template[...]
    var output = ""
    while let start = remaining.firstIndex(of: "{"),
          let end = remaining[start...].firstIndex(of: "}") {
        output.append(contentsOf: remaining[..<start])
        if let index = Int(remaining[remaining.index(after: start)..<end]), arguments.indices.contains(index) {
            output += arguments[index].description
        } else {
            output.append(contentsOf: remaining[start...end])
        }
        remaining = remaining[remaining.index(after: end)...]
    }
    output.append(contentsOf: remaining)
    return output
}
