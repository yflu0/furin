import SwiftUI

struct UpdateDetails: View {
  @ObservedObject var model: SettingsModel
  @Environment(\.openURL) private var openURL
  private func t(_ key: String) -> String { model.t(key) }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        Text(t("Version") + " " + UpdateChecker.currentVersion)
        Spacer()
        if model.updateState == .checking { ProgressView().controlSize(.small) }
        Button(t(actionTitle)) { model.checkForUpdates() }.disabled(model.updateState == .checking || model.working)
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
      installation(update)
    }.padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func installation(_ update: AvailableUpdate) -> some View {
    switch model.installPhase {
    case .downloading(let bytes, let total):
      HStack {
        if total > 0 {
          ProgressView(value: Double(min(bytes, total)), total: Double(total))
          Text((Double(bytes) / Double(total)).formatted(.percent.precision(.fractionLength(0))))
        } else {
          ProgressView().controlSize(.small)
          Text(t("Downloading…"))
          Spacer()
        }
        Text(ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))
        Button(t("Cancel")) { model.cancelDownload() }
      }.font(.callout).monospacedDigit()
    case .verifying: activity("Verifying disk image…")
    case .preparing: activity("Preparing installation…")
    case .idle, .failed:
      installActions(update)
    }
  }

  private func activity(_ key: String) -> some View {
    HStack { ProgressView().controlSize(.small); Text(t(key)).font(.callout) }
  }

  private func installActions(_ update: AvailableUpdate) -> some View {
    let reason = update.dmg == nil || update.checksum == nil ? InstallFailure.assets :
      UpdateInstaller.locationFailure(Bundle.main.bundleURL)
    let failure: String? = if case .failed(let message) = model.installPhase { message } else { nil }
    return VStack(alignment: .leading, spacing: 8) {
      if let message = failure ?? reason?.rawValue {
        Label(t(message), systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.secondary)
      }
      HStack(spacing: 8) {
        Spacer(minLength: 0)
        Button(t("View Release Notes")) { openURL(update.page) }
        if let dmg = update.dmg, reason != nil || failure != nil {
          Button(t("Download DMG")) { openURL(dmg) }
        }
        Button(t(failure == nil ? "Download & Install" : "Retry")) { model.installUpdate(update) }
          .actionStyle(true).disabled(reason != nil || model.working)
      }
      Text(t("After replacing an unnotarized build, refresh permissions in Setup."))
        .font(.caption).foregroundStyle(.secondary)
    }
  }
}
