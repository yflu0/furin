import SwiftUI

struct CleanupReport: Decodable, Equatable {
  struct Item: Decodable, Equatable {
    enum Status: String, Decodable { case absent, planned, removed, failed, deferred }
    let category: String
    let path: String
    let status: Status
    let reason: String?
  }
  let items: [Item]
  let failed: Int
}

enum CleanupPhase: Equatable {
  case idle, confirm, running, finished(CleanupReport), failed(String), quitting

  var presentsSheet: Bool {
    self != .idle && self != .quitting
  }

  var locksSettings: Bool {
    switch self {
    case .idle, .confirm: false
    default: true
    }
  }
}

struct CleanupSheet: View {
  @ObservedObject var model: SettingsModel
  let quitAfterCleanup: () -> Void
  private static let maximumDetailHeight: CGFloat = 215
  private func t(_ key: String) -> String { model.t(key) }

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      switch model.cleanup {
      case .idle, .quitting: EmptyView()
      case .confirm: confirmation
      case .running:
        HStack { ProgressView().controlSize(.small); Text(t("Cleaning up…")) }
      case .finished(let report): result(report)
      case .failed(let reason):
        Text(t("Cleanup needs attention")).font(.title2.bold())
        Text(reason).textSelection(.enabled)
        actions(retry: true)
      }
    }.padding(24).frame(width: 480, alignment: .leading)
      .interactiveDismissDisabled(model.cleanup.locksSettings)
  }

  private var confirmation: some View {
    Group {
      Label(t("Clean up all Furin data?"), systemImage: "trash").font(.title2.bold())
      Text(t("This permanently removes the following items:"))
      VStack(alignment: .leading, spacing: 7) {
        ForEach(["Background services and the CLI", "Furin skills and MCP entries in connected agents",
                 "Local watches, data and logs", "App preferences and caches", "Browser native messaging manifest"], id: \.self) {
          Text("• " + t($0))
        }
      }
      Text(t("Other apps, skills and MCP servers are preserved.")).foregroundStyle(.secondary)
      HStack {
        Spacer()
        Button(t("Cancel")) { model.cancelCleanup() }.keyboardShortcut(.defaultAction)
        Button(t("Clean Up"), role: .destructive) { Task { await model.executeCleanup() } }
          .buttonStyle(.borderedProminent).tint(.red)
      }
    }
  }

  private func result(_ report: CleanupReport) -> some View {
    let removed = report.items.filter { $0.status == .removed }
    let groups = Dictionary(grouping: removed, by: \.category)
    let details = VStack(alignment: .leading, spacing: 8) {
      if removed.isEmpty { Text(t("No items removed.")) }
      ForEach(groups.keys.sorted(), id: \.self) { key in
        Text(t("cleanup." + key) + " · " + String(groups[key]?.count ?? 0))
      }
      ForEach(Array(report.items.enumerated()), id: \.offset) { _, item in
        if item.status == .failed {
          Label(item.path, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
          Text(item.reason ?? t("Operation failed.")).font(.caption)
        }
        if item.status == .deferred { Text(t("The settings lock is removed when Furin quits.")) }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .textSelection(.enabled)
    return VStack(alignment: .leading, spacing: 14) {
      Text(t(report.failed == 0 ? "Cleanup complete" : "Cleanup needs attention")).font(.title2.bold())
      ViewThatFits(in: .vertical) {
        details.fixedSize(horizontal: false, vertical: true)
        ScrollView { details }.frame(height: Self.maximumDetailHeight)
      }
      .frame(maxHeight: Self.maximumDetailHeight)
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityElement(children: .contain)
      .accessibilityIdentifier("cleanupDetails")
      if report.failed == 0 {
        Text(t("Quit Furin and drag Furin.app to the Trash. If installed, remove the Chrome extension in your browser."))
          .fixedSize(horizontal: false, vertical: true)
      }
      actions(retry: report.failed > 0)
    }
  }

  private func actions(retry: Bool) -> some View {
    HStack {
      Spacer()
      if retry { Button(t("Try Again")) { Task { await model.executeCleanup() } } }
      Button(t("Quit Furin"), action: quitAfterCleanup).keyboardShortcut(.defaultAction)
    }
  }
}
