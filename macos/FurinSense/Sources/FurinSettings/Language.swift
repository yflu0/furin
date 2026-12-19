import Foundation

enum InterfaceLanguage: String, CaseIterable {
  case system, simplifiedChinese = "zh-Hans", english = "en"

  func identifier(preferred: [String] = Locale.preferredLanguages) -> String {
    switch self {
    case .english, .simplifiedChinese: return rawValue
    case .system:
      guard let first = preferred.first else { return "en" }
      let language = Locale.Language(identifier: first)
      return language.languageCode?.identifier == "zh" && language.script?.identifier == "Hans" ? "zh-Hans" : "en"
    }
  }

  func text(_ key: String) -> String {
    Self.tables[identifier()]?.localizedString(forKey: key, value: key, table: "Localizable") ?? key
  }
  private static let tables: [String: Bundle] = {
    var result: [String: Bundle] = [:]
    for id in ["en", "zh-Hans"] {
      let path = Bundle.main.path(forResource: id, ofType: "lproj") ?? Bundle.module.path(forResource: id, ofType: "lproj")
      if let path { result[id] = Bundle(path: path) }
    }
    return result
  }()
}
