import SwiftUI

struct SettingsWindow: View {
  @ObservedObject var model: SettingsModel
  @Environment(\.openURL) private var openURL

  var body: some View {
    HStack(spacing: 0) {
      List(SectionPage.allCases, selection: $model.page) { page in
        Label(page.rawValue, systemImage: page.icon).tag(page)
      }
      .listStyle(.sidebar)
      .frame(width: 138)
      Divider()
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          Text(model.page.rawValue).font(.title.bold())
          Spacer()
          if model.page != .about {
            Button {
              Task {
                await model.refresh()
                if model.page == .settings { await model.refreshServices() }
                if model.page == .setup { await model.refreshIntegrations() }
              }
            } label: { Label("Refresh", systemImage: "arrow.clockwise") }
            .disabled(model.refreshing)
          }
        }
        Divider()
        ScrollView {
          VStack(alignment: .leading, spacing: 14) {
            switch model.page {
            case .status: status
            case .setup: setup
            case .settings: settings
            case .about: about
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }
        if let message = model.statusError ?? model.feedback {
          Divider()
          Text(message).font(.callout).textSelection(.enabled)
        }
      }.padding(20)
    }
    .frame(minWidth: 620, minHeight: 420)
    .task(id: model.page) {
      if model.page == .settings { await model.refreshServices() }
      if model.page == .setup { await model.refreshIntegrations() }
    }
  }

  private var status: some View {
    Group {
      LabeledContent("Daemon", value: reachability(model.snapshot?.daemon != nil))
      LabeledContent("FurinSense", value: reachability(model.snapshot?.sense != nil))
      Divider()
      Text("Active watches").font(.headline)
      if let daemon = model.snapshot?.daemon {
        if daemon.jobs.isEmpty { Text("No active watches.").foregroundStyle(.secondary) }
        ForEach(daemon.jobs) { job in
          VStack(alignment: .leading, spacing: 3) {
            HStack {
              Text(job.probe).bold()
              Text(job.state).foregroundStyle(.secondary)
              Spacer()
              Button("Cancel") { model.perform(["cancel", job.id], success: "Watch cancelled.") }
                .disabled(model.working)
            }
            Text(job.condition).font(.body.monospaced()).textSelection(.enabled)
            Text(job.id).font(.caption.monospaced()).textSelection(.enabled)
            Text("Deadline · " + job.due.formatted()).font(.caption)
          }
          Divider()
        }
        Text("Recent activity").font(.headline)
        if daemon.activity.isEmpty { Text("No observations or events yet.").foregroundStyle(.secondary) }
        ForEach(daemon.activity) { row in
          VStack(alignment: .leading) {
            LabeledContent(row.kind.capitalized, value: row.date.formatted())
            Text(row.job).font(.caption.monospaced()).textSelection(.enabled)
          }
        }
      } else {
        Text("Connect the daemon to view watches and recent activity.").foregroundStyle(.secondary)
      }
    }
  }
  private func reachability(_ online: Bool) -> String {
    model.snapshot == nil ? "Unavailable" : (online ? "Running" : "Offline")
  }
  private func permission(_ name: String, _ granted: Bool, _ pane: String) -> some View {
    HStack {
      VStack(alignment: .leading) {
        Text(name)
        Text(granted ? "Granted" : "Not granted").font(.caption).foregroundStyle(.secondary)
      }
      Spacer()
      Button("Open System Settings") {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?" + pane) {
          openURL(url)
        }
      }
    }
  }
  private var setup: some View {
    Group {
      Text("Privacy permissions").font(.headline)
      permission("Screen Recording", model.screenGranted, "Privacy_ScreenCapture")
      permission("Accessibility", model.axGranted, "Privacy_Accessibility")
      Divider()
      Text("Agent integration").font(.headline)
      LabeledContent("~/.local/bin/furin") {
        Button("Install CLI Link") { model.perform(["cli", "install"], success: "CLI linked at ~/.local/bin/furin.") }
      }
      ForEach(AgentBrand.allCases, id: \.self) { brand in
        let target = brand.rawValue
        let skill = model.skills[target]
        let server = model.servers[target]
        HStack(alignment: .top, spacing: 10) {
          brand.icon
          VStack(alignment: .leading, spacing: 6) {
            HStack {
              Text(brand.title).bold()
              Spacer()
              if skill != nil || server != nil {
                Text(skill?.detected == true || server?.detected == true ? "Detected" : "Not detected")
                  .font(.caption).foregroundStyle(.secondary)
              }
            }
            if let skill { integration(skill, kind: "skill") }
            if let server { integration(server, kind: "mcp") }
            if brand == .pi {
              Text("Pi uses the Skill and CLI. Copy MCP JSON for a custom adapter.").font(.caption).foregroundStyle(.secondary)
            } else if brand == .other {
              Text("Shared skills in ~/.agents/skills. Paste MCP JSON into your client configuration.").font(.caption).foregroundStyle(.secondary)
            }
          }
        }
        Divider()
      }
      if let error = model.integrationError { Text(error).foregroundStyle(.secondary) }
      LabeledContent("MCP server") {
        Button("Copy MCP JSON") { model.perform(["mcp", "install", "--target", "json"], success: "MCP configuration copied.", copyJSON: true) }
      }
      Divider()
      LabeledContent("Chrome host manifest", value: model.snapshot.map { $0.chromeHost ? "Registered" : "Not registered" } ?? "Unavailable")
      Button("Show Chrome Extension in Finder") { model.showExtension() }
    }.disabled(model.working)
  }
  private func integration(_ entry: Integration, kind: String) -> some View {
    let title = kind == "skill" ? "Skill" : "MCP"
    let connected = entry.status == "connected"
    return HStack {
      Text(title)
      Text(entry.status.capitalized).font(.caption).foregroundStyle(.secondary)
      Spacer()
      switch entry.status {
      case "connected", "disconnected":
        Button(connected ? "Disconnect" : "Connect") {
          model.perform([kind, connected ? "uninstall" : "install", "--target", entry.target],
                        success: "\(entry.target.capitalized) \(title) \(connected ? "disconnected" : "connected").")
        }.accessibilityLabel("\(connected ? "Disconnect" : "Connect") \(entry.target) \(title)")
      case "manual":
        Button("Copy Snippet") {
          model.perform(["mcp", "install", "--target", entry.target, "--dry-run"],
                        success: "MCP entry copied for manual editing.", copyJSON: true)
        }
      default:
        Button("Show File") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: entry.path)]) }
      }
    }.help(entry.path.isEmpty ? "Copy the entry into your client configuration." : entry.path)
  }
  private var settings: some View {
    Group {
      Text("Background services").font(.headline)
      LabeledContent("sh.furin.daemon", value: agentStatus(model.agents?.installed, model.agents?.loaded))
      LabeledContent("sh.furin.sense", value: agentStatus(model.agents?.sense.installed, model.agents?.sense.loaded))
      HStack {
        Button("Install & Enable") { model.perform(["service", "install"], success: "Background services enabled.") }
        Button("Disable & Uninstall") { model.perform(["service", "uninstall"], success: "Background services removed.") }
      }.disabled(model.working)
      if let error = model.serviceError { Text(error).foregroundStyle(.secondary) }
      Text("Services start at login and keep running after you quit the menu bar app.").font(.callout).foregroundStyle(.secondary)
      Divider()
      Text("Data and logs").font(.headline)
      Text(model.stateDir.path).textSelection(.enabled)
      Text("furin.sock · sense.sock").font(.body.monospaced())
      Text("state.db stores watches, observations and delivery history.").foregroundStyle(.secondary)
      Button("Open Data & Logs Folder") { model.showData() }
    }
  }
  private func agentStatus(_ installed: Bool?, _ loaded: Bool?) -> String {
    guard let installed, let loaded else { return "Unavailable" }
    return (installed ? "Installed" : "Not installed") + (loaded ? " · Loaded" : " · Unloaded")
  }
  private var about: some View {
    VStack(alignment: .leading, spacing: 14) {
      if let url = Bundle.main.url(forResource: "Furin", withExtension: "icns"),
        let icon = NSImage(contentsOf: url) {
        Image(nsImage: icon).resizable().frame(width: 80, height: 80).accessibilityHidden(true)
      }
      Text("Furin").font(.largeTitle.weight(.medium))
      Text("Version " + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "Unknown"))
      Text("Silent until the wind moves.").foregroundStyle(.secondary)
      Divider()
      Text("MIT License")
      Link("GitHub project (publisher placeholder)", destination: URL(string: "https://github.com/OWNER/furin")!)
      Text("Product names and logos are trademarks of their respective owners.").font(.caption).foregroundStyle(.secondary)
    }
  }
}


private enum AgentBrand: String, CaseIterable {
  case claude, codex, agy, pi, omp, opencode, cursor, other
  var title: String {
    switch self {
    case .claude: "Claude Code"
    case .codex: "Codex"
    case .agy: "Antigravity (agy)"
    case .pi: "Pi"
    case .omp: "OMP (Oh My Pi)"
    case .opencode: "OpenCode"
    case .cursor: "Cursor (Grok Build)"
    case .other: "Other (~/.agents)"
    }
  }
  var icon: some View {
    Group {
      if let url = Bundle.main.url(forResource: rawValue, withExtension: "png", subdirectory: "agent-icons"),
         let image = NSImage(contentsOf: url) {
        Image(nsImage: image).resizable()
      } else {
        Image(systemName: "terminal").resizable().scaledToFit()
      }
    }.frame(width: 28, height: 28).accessibilityHidden(true)
  }
}
