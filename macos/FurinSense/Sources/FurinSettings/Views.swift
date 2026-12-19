import SwiftUI

private enum Health {
  case good, attention, idle
  var symbol: String {
    switch self { case .good: "checkmark.circle.fill"; case .attention: "exclamationmark.triangle.fill"; case .idle: "circle" }
  }
  var color: Color {
    switch self { case .good: .green; case .attention: .orange; case .idle: .secondary }
  }
}

private struct Indicator: View {
  let label: String
  let health: Health
  var body: some View {
    Label(label, systemImage: health.symbol).font(.callout.weight(.medium)).foregroundStyle(health.color)
  }
}
private extension View {
  @ViewBuilder func panel() -> some View {
    let content = padding(14).frame(maxWidth: .infinity, alignment: .leading)
    let shape = RoundedRectangle(cornerRadius: 14)
    #if compiler(>=6.2)
    if #available(macOS 26, *) {
      // Keep text and controls in the foreground layer during glass compositing.
      content.background { Color.clear.glassEffect(.regular, in: shape) }
    } else {
      content.background(.regularMaterial, in: shape).overlay(shape.stroke(.quaternary))
    }
    #else
    content.background(.regularMaterial, in: shape).overlay(shape.stroke(.quaternary))
    #endif
  }
  @ViewBuilder func actionStyle(_ prominent: Bool) -> some View {
    if prominent { buttonStyle(.borderedProminent) } else { buttonStyle(.bordered) }
  }
}

struct SettingsWindow: View {
  @ObservedObject var model: SettingsModel
  @Environment(\.openURL) private var openURL
  private func t(_ key: String) -> String { model.t(key) }
  private let example = "furin watch fs /tmp/furin-ready --until 'exists()' --wake notify"
  var body: some View {
    Group {
      if let step = model.guideStep {
        guide(step)
      } else {
        NavigationSplitView {
          List(SectionPage.allCases, selection: $model.page) { page in
            Label(t(page.rawValue), systemImage: page.icon).tag(page)
          }.navigationSplitViewColumnWidth(min: 125, ideal: 145, max: 190)
        } detail: {
          ScrollView {
            VStack(alignment: .leading, spacing: 16) {
              Text(t(model.page.rawValue)).font(.title.bold())
              switch model.page {
              case .status: overview
              case .setup: setup
              case .settings: settings
              case .about: about
              }
              feedback
            }.padding(18).frame(maxWidth: .infinity, alignment: .leading)
          }
          .toolbar {
            ToolbarItemGroup {
              Button { Task { await refresh() } } label: { Label(t("Refresh"), systemImage: "arrow.clockwise") }
                .disabled(model.refreshing)
              Button { model.guideStep = 0 } label: { Label(t("Run Setup Guide"), systemImage: "book") }
            }
          }
        }
      }
    }
    .environment(\.locale, Locale(identifier: model.language.identifier()))
    .frame(minWidth: 680, minHeight: 500)
    .task(id: model.page) { await refresh() }
    .task(id: model.guideStep) { if model.guideStep != nil { await refresh() } }
  }
  private func refresh() async {
    await model.refresh()
    await model.refreshIntegrations()
    if model.page == .settings || model.guideStep != nil { await model.refreshServices() }
  }
  @ViewBuilder private var feedback: some View {
    if let message = model.statusError ?? model.integrationError ?? model.serviceError {
      Label(t("Could not refresh status.") + " " + t(message), systemImage: "exclamationmark.triangle").textSelection(.enabled)
    }
    if let message = model.feedback { Text(t(message)).font(.callout).textSelection(.enabled) }
    if let detail = model.failureDetails {
      DisclosureGroup(t("Technical details")) { Text(t(detail)).textSelection(.enabled) }
    }
  }
  private func state(_ label: String, _ health: Health) -> some View { Indicator(label: t(label), health: health) }
  private func card<Content: View>(_ name: String, @ViewBuilder _ content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 5) {
      Text(t(name)).font(.headline)
      content()
    }.frame(minHeight: 70, alignment: .topLeading).panel()
  }
  private var overview: some View {
    let daemon = model.snapshot?.daemon
    let sense = model.snapshot?.sense
    return VStack(alignment: .leading, spacing: 14) {
      LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 10) {
        card("Daemon") {
          state(daemon == nil ? "Offline" : "Running", daemon == nil ? .attention : .good)
          if let pid = daemon?.pid { Text("PID \(pid) · v\(daemon?.version ?? "—")").font(.caption.monospacedDigit()) }
        }
        card("FurinSense") {
          state(sense == nil ? "Offline" : (sense?.ocrReady == true ? "OCR ready" : "OCR on demand"), sense == nil ? .attention : .good)
          Text(t("Screen Recording") + " " + t(model.screenGranted ? "Granted" : "Not granted") + " · " + t("Accessibility") + " " + t(model.axGranted ? "Granted" : "Not granted")).font(.caption)
        }
        card("Active watches") {
          Text(daemon.map { String($0.jobs.count) } ?? "—").font(.title.monospacedDigit())
          Text(t("Recorded matches") + " · " + (daemon?.matches.map(String.init) ?? "—")).font(.caption)
        }
        Button { model.page = .setup } label: {
          card("Connected agents") {
            Text(model.skills.isEmpty ? "— / 8" : "\(model.connectedCount) / 8").font(.title.monospacedDigit())
            Label(t("Manage integrations"), systemImage: "chevron.right").font(.caption)
          }
        }.buttonStyle(.plain)
      }
      VStack(alignment: .leading, spacing: 10) {
        Text(t("Active watches")).font(.headline)
        if let jobs = daemon?.jobs, !jobs.isEmpty {
          ForEach(jobs) { job in
            HStack {
              VStack(alignment: .leading) {
                Text(job.probe + " · " + (job.target ?? job.id)).bold().textSelection(.enabled)
                Text(job.condition).font(.body.monospaced()).textSelection(.enabled)
                Text(t(job.state) + " · " + t("Deadline") + " " + job.due.formatted() + " · " + job.id).font(.caption)
              }
              Spacer()
              Button(t("Cancel")) { model.perform(["cancel", job.id], success: "Watch cancelled.") }
            }
          }
        } else {
          Label(t(daemon == nil ? "Start the daemon to see active watches." : "Watch a file or API to see its progress here."), systemImage: "waveform")
          Button(t("Copy example command")) { model.copy(example) }
        }
      }.panel()
      VStack(alignment: .leading, spacing: 8) {
        Text(t("Recent activity")).font(.headline)
        if let rows = daemon?.activity, !rows.isEmpty {
          ForEach(rows) { row in
            HStack(alignment: .top) {
              Text(row.date, style: .time).monospacedDigit().foregroundStyle(.secondary)
              VStack(alignment: .leading) {
                Text(t(row.kind) + " · " + (row.target ?? row.job)).textSelection(.enabled)
                Text((row.summary ?? "") + " · " + row.job).font(.caption).foregroundStyle(.secondary)
              }
            }
          }
        } else { Text(t("No observations or events yet.")).foregroundStyle(.secondary) }
      }.panel()
    }
  }
  private var languagePicker: some View {
    Picker(t("Language"), selection: $model.language) {
      Text(t("Follow system")).tag(InterfaceLanguage.system)
      Text("简体中文").tag(InterfaceLanguage.simplifiedChinese)
      Text("English").tag(InterfaceLanguage.english)
    }.pickerStyle(.segmented)
  }
  private func permission(_ name: String, _ granted: Bool, _ pane: String) -> some View {
    HStack {
      VStack(alignment: .leading) {
        Text(t(name))
        state(granted ? "Granted" : "Not granted", granted ? .good : .attention)
      }
      Spacer()
      Button(t("Open System Settings")) {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?" + pane) { openURL(url) }
      }.actionStyle(!granted)
    }
  }
  private var permissions: some View {
    VStack(alignment: .leading, spacing: 10) {
      permission("Screen Recording", model.screenGranted, "Privacy_ScreenCapture")
      permission("Accessibility", model.axGranted, "Privacy_Accessibility")
    }
  }
  private var cli: some View {
    HStack {
      VStack(alignment: .leading) {
        Text("~/.local/bin/furin").font(.body.monospaced())
        state(model.cliInstalled ? "Installed" : "Not installed", model.cliInstalled ? .good : .attention)
      }
      Spacer()
      Button(t(model.cliInstalled ? "Reinstall" : "Install CLI Link")) {
        model.perform(["cli", "install"], success: "CLI linked at ~/.local/bin/furin.")
      }.actionStyle(!model.cliInstalled)
    }
  }
  private var setup: some View {
    Group {
      cli
      Divider()
      Text(t("Privacy permissions")).font(.headline)
      permissions
      Divider()
      Text(t("Agent integration")).font(.headline)
      integrations
      Button(t("Copy MCP JSON")) { model.perform(["mcp","install","--target","json"],success:"MCP configuration copied.",copyJSON:true) }
      Divider()
      state(model.snapshot?.chromeHost == true ? "Chrome host registered" : "Chrome host not registered", model.snapshot?.chromeHost == true ? .good : .idle)
      extensionButton
    }.disabled(model.working)
  }
  private var integrations: some View {
    ForEach(AgentBrand.allCases, id: \.self) { brand in
      let skill = model.skills[brand.rawValue]
      let server = model.servers[brand.rawValue]
      let detected = skill?.detected == true || server?.detected == true
      HStack(alignment: .top, spacing: 10) {
        brand.icon
        VStack(alignment: .leading, spacing: 7) {
          HStack { Text(t(brand.title)).font(.headline); Spacer(); state(detected ? "Detected" : "Not detected", detected ? .good : .idle) }
          if let skill { integration(skill, kind: "skill") }
          if let server { integration(server, kind: "mcp") }
          if brand == .pi { Text(t("Pi uses the Skill and CLI.")).font(.caption) }
          if brand == .cursor { Text(t("Also supports Grok Build.")).font(.caption) }
          if brand == .other { Text("~/.agents/skills").font(.caption.monospaced()) }
        }
      }
      Divider()
    }
  }
  private func integration(_ entry: Integration, kind: String) -> some View {
    let connected = entry.status == "connected"
    return HStack {
      Text(kind == "skill" ? "Skill" : "MCP")
      state(entry.status, connected ? .good : entry.status == "conflict" ? .attention : .idle)
      Spacer()
      switch entry.status {
      case "connected", "disconnected":
        Button(t(connected ? "Disconnect" : "Connect")) {
          model.perform([kind, connected ? "uninstall" : "install", "--target", entry.target],
                        success: connected ? "Integration disconnected." : "Integration connected.")
        }.accessibilityLabel(t(connected ? "Disconnect" : "Connect") + " " + t(AgentBrand(rawValue: entry.target)?.title ?? entry.target) + " " + kind.uppercased())
      case "manual":
        Button(t("Copy Snippet")) {
          model.perform(["mcp","install","--target",entry.target,"--dry-run"],success:"MCP configuration copied.",copyJSON:true)
        }
      default:
        Button(t("Show File")) { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: entry.path)]) }
      }
    }.help(entry.path)
  }
  private var services: some View {
    let agents = model.agents
    return VStack(alignment: .leading, spacing: 10) {
      service("sh.furin.daemon", agents?.installed, agents?.loaded)
      service("sh.furin.sense", agents?.sense.installed, agents?.sense.loaded)
      HStack {
        Button(t("Install & Enable")) { model.perform(["service","install"],success:"Background services enabled.") }
          .actionStyle(agents?.loaded != true || agents?.sense.loaded != true)
        Button(t("Disable & Uninstall")) { model.perform(["service","uninstall"],success:"Background services removed.") }
      }
    }.disabled(model.working)
  }
  private func service(_ name: String, _ installed: Bool?, _ loaded: Bool?) -> some View {
    HStack {
      Text(name).font(.body.monospaced()); Spacer()
      state(loaded == true ? "Running" : installed == true ? "Installed, stopped" : installed == nil ? "Unavailable" : "Not installed", loaded == true ? .good : .attention)
    }
  }
  private var settings: some View {
    Group {
      languagePicker
      Toggle(t("Show icon in Dock"), isOn: $model.showInDock)
      Button(t("Run Setup Guide")) { model.guideStep = 0 }
      Divider()
      Text(t("Background services")).font(.headline)
      services
      Text(t("Services keep running after you quit Furin.")).font(.caption)
      Divider()
      Text(t("Data and logs")).font(.headline)
      Text(model.stateDir.path).textSelection(.enabled)
      Text("furin.sock · sense.sock · state.db").font(.body.monospaced())
      Button(t("Open Data & Logs Folder")) { model.showData() }
    }
  }
  private var appIcon: some View {
    Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 72, height: 72)
  }
  private var extensionButton: some View {
    Button(t("Show Chrome Extension in Finder")) { model.showExtension() }
  }
  private var about: some View {
    Group {
      appIcon
      Text("Furin").font(.largeTitle)
      Text(t("Version") + " " + (Bundle.main.object(forInfoDictionaryKey:"CFBundleShortVersionString") as? String ?? "—"))
      Text(t("Silent until the wind moves."))
      Divider()
      Text(t("MIT License"))
      Link(t("GitHub project (publisher placeholder)"), destination: URL(string:"https://github.com/OWNER/furin")!)
      Text(t("Product names and logos are trademarks of their respective owners.")).font(.caption)
    }
  }
  private func guide(_ step: Int) -> some View {
    let steps = ["Welcome to Furin","CLI and background services","Privacy permissions","Connect your agents","Try Furin"]
    return VStack(alignment: .leading, spacing: 16) {
      HStack {
        Text("\(step+1) / 5").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
        Spacer()
        Button(t("Skip")) { model.finishGuide() }
      }
      Text(t(steps[step])).font(.largeTitle.weight(.semibold))
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          switch step {
          case 0:
            appIcon
            Text(t("Let Furin watch locally at zero tokens and wake your session when the state changes."))
            languagePicker
          case 1:
            if !model.cliInstalled || model.agents?.loaded != true || model.agents?.sense.loaded != true {
              Button(t("Set up CLI and services")) {
                model.perform(["service", "install"], first: ["cli", "install"], success: "Background services enabled.")
              }.buttonStyle(.borderedProminent)
            }
            cli; Divider(); services
          case 2: permissions; Text(t("API, file and Chrome watches can skip this step."))
          case 3: integrations
          default:
            extensionButton
            Text("furin doctor").font(.body.monospaced()).textSelection(.enabled)
            Button(t("Copy command")) { model.copy("furin doctor") }
          }
          feedback
        }.frame(maxWidth:.infinity,alignment:.leading).padding(2)
      }
      Divider()
      HStack {
        if step > 0 { Button(t("Back")) { model.guideStep = step - 1 } }
        Spacer()
        Button(t(step == 4 ? "Finish" : "Continue")) {
          if step == 4 { model.finishGuide() } else { model.guideStep = step + 1 }
        }.keyboardShortcut(.defaultAction)
      }
    }.padding(28).disabled(model.working)
  }
}
private enum AgentBrand: String, CaseIterable {
  case claude, codex, agy, pi, omp, opencode, cursor, other
  var title: String {
    switch self {
    case .claude: "Claude Code"
    case .codex: "Codex"
    case .agy: "Antigravity"
    case .pi: "Pi"
    case .omp: "Oh My Pi"
    case .opencode: "OpenCode"
    case .cursor: "Cursor"
    case .other: "Other Agents"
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
