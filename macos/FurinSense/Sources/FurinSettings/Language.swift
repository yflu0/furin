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
    // The packaged app contains the tables directly. SwiftPM puts them in a resource bundle.
    let resources: Bundle = Bundle.main.bundleIdentifier == "sh.furin.app" ? .main : .module
    var result: [String: Bundle] = [:]
    for language in [Self.english, .simplifiedChinese] {
      // SwiftPM's native build system lowercases localization directory names.
      guard let name = resources.localizations.first(where: {
        $0.caseInsensitiveCompare(language.rawValue) == .orderedSame
      }), let directory = resources.resourceURL?.appendingPathComponent(name + ".lproj") else { continue }
      result[language.rawValue] = Bundle(url: directory)
    }
    return result
  }()
}
