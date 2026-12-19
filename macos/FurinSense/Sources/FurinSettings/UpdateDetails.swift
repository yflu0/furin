import SwiftUI

struct UpdateDetails: View {
  @ObservedObject var model: SettingsModel
  @Environment(\.openURL) private var openURL
  private func t(_ key: String) -> String { model.t(key) }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        Text(verbatim: "Furin v" + UpdateChecker.currentVersion)
        Spacer()
        if model.updateState == .checking { ProgressView().controlSize(.small) }
        Button(t(actionTitle)) { model.checkForUpdates() }.disabled(model.updateState == .checking)
      }.frame(minHeight: 46)
      feedback
    }
  }

  private var actionTitle: String {
    switch model.updateState {
    case .checking: "Checking…"
    case .failed: "Retry"
    default: "Check for Updates"
    }
  }

  @ViewBuilder private var feedback: some View {
    switch model.updateState {
    case .idle, .checking: EmptyView()
    case .current:
      Label(t("Furin is up to date."), systemImage: "checkmark.circle")
        .font(.callout).foregroundStyle(.secondary).padding(.bottom, 10)
    case .failed(let error):
      Label(t(error.rawValue), systemImage: "exclamationmark.triangle")
        .font(.callout).foregroundStyle(.secondary).padding(.bottom, 10)
    case .available(let update):
      Hairline()
      releaseDetails(update)
    }
  }

  private func releaseDetails(_ update: AvailableUpdate) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(String(format: t("Furin %@ is available."), update.tag)).font(.headline)
      if !update.summary.isEmpty {
        Text(verbatim: update.summary).font(.callout).lineLimit(3).textSelection(.enabled)
      }
      HStack {
        Button(t("Open Release Page")) { openURL(update.page) }
        if let dmg = update.dmg {
          Button(t("Download DMG")) { openURL(dmg) }.actionStyle(true)
        }
      }
      Text(t("After replacing an unnotarized build, refresh permissions in Setup."))
        .font(.caption).foregroundStyle(.secondary)
    }.padding(.vertical, 12)
  }
}
