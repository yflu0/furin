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
struct SettingsWindow: View {
  @ObservedObject var model: SettingsModel
  @Environment(\.openURL) private var openURL
  private func t(_ key: String) -> String { model.t(key) }
  private let example = "furin watch fs /tmp/furin-ready --until 'exists()' --wake notify"
  @Environment(\.displayScale) private var scale
  private var version: String { UpdateChecker.currentVersion }
  var body: some View {
    Group {
      if let step = model.guideStep {
        guide(step)
      } else {
        HStack(spacing: 0) {
          sidebar.frame(width: 205).background(Color.furinSidebar)
          Color.furinEdge.frame(width: 1 / scale)
          GeometryReader { geometry in
            VStack(alignment: .leading, spacing: 0) {
              HStack {
                Text(t(model.page.rawValue)).font(.system(size: 24, weight: .semibold))
                Spacer()
                Button { Task { await refresh(permissions: true) } } label: { Label(t("Refresh"), systemImage: "arrow.clockwise") }
                  .disabled(model.refreshing)
                Button { model.guideStep = 0 } label: { Label(t("Setup guide"), systemImage: "book") }
              }.padding(.horizontal, 28).padding(.top, 24).padding(.bottom, 22)
              pageContent(width: geometry.size.width)
            }
          }
        }
      }
    }
    .background(Color.furinCanvas).ignoresSafeArea(.container, edges: .top)
    .buttonStyle(QuietButton())
    .environment(\.locale, Locale(identifier: model.language.identifier()))
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .task(id: model.page) { await refresh() }
    .task(id: model.guideStep) { if model.guideStep != nil { await refresh() } }
  }
  private func pageContent(width: CGFloat) -> some View {
    ScrollViewReader { reader in
      ScrollView {
        VStack(alignment: .leading, spacing: 22) {
          switch model.page {
          case .status: overview(columns: width >= 690 ? 4 : 2)
          case .setup: setup
          case .settings: settings
          case .about: about
          }
          feedback
        }.frame(maxWidth: .infinity, alignment: .leading)
          .padding(.horizontal, 28).padding(.bottom, 28)
      }.task(id: model.revealUpdates) {
        if model.revealUpdates && model.page == .settings {
          reader.scrollTo("updates", anchor: .top)
          model.revealUpdates = false
        }
      }
    }.id(model.page)
  }
  private var sidebar: some View {
    VStack(alignment: .leading, spacing: 22) {
      navGroup("Monitor", [.status])
      navGroup("Configuration", [.setup, .settings, .about])
      Spacer()
      Button { model.page = .settings } label: {
        HStack(spacing: 8) {
          Circle().fill(model.snapshot?.daemon == nil ? Color.orange : .green).frame(width: 6, height: 6)
          Text("v" + version).font(.caption.monospacedDigit())
        }.foregroundStyle(.secondary).padding(8)
      }.buttonStyle(.plain).help(model.menuStatus)
    }.padding(.horizontal, 12).padding(.top, 54).padding(.bottom, 14)
  }
  private func navGroup(_ name: String, _ pages: [SectionPage]) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(t(name)).font(.system(size: 11)).foregroundStyle(.secondary).padding(.leading, 12).padding(.bottom, 4)
      ForEach(pages) { page in
        let selected = page == model.page
        Button { model.page = page } label: {
          HStack(spacing: 10) {
            Image(systemName: page.icon).frame(width: 19)
            Text(t(page.rawValue))
          }.font(.system(size: 14, weight: selected ? .semibold : .regular))
            .padding(.horizontal, 12).frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
            .foregroundStyle(selected ? Color.accentColor : Color.secondary)
            .background(selected ? Color.accentColor.opacity(0.16) : .clear, in: RoundedRectangle(cornerRadius: 10))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
  }
  private func refresh(permissions: Bool = false) async {
    if permissions { await model.refreshPermissions() } else { await model.refresh() }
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
  private func metric<Detail: View>(_ name: String, value: String, icon: String, tint: Color, @ViewBuilder detail: () -> Detail) -> some View {
    VStack(alignment: .leading, spacing: 7) {
      HStack(spacing: 4) {
        Image(systemName: icon).foregroundStyle(tint).frame(width: 32, height: 32)
          .background(tint.opacity(0.11), in: RoundedRectangle(cornerRadius: 9))
        Spacer(minLength: 0)
        detail().font(.system(size: 10)).foregroundStyle(.secondary).multilineTextAlignment(.trailing)
      }.frame(height: 32)
      Text(t(name)).font(.caption).foregroundStyle(.secondary).padding(.top, 3)
      Text(value).font(.system(size: 19, weight: .semibold)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.78)
    }.panel()
  }
  private func overview(columns: Int) -> some View {
    let daemon = model.snapshot?.daemon
    return VStack(alignment: .leading, spacing: 22) {
      overviewMetrics(columns: columns, daemon: daemon)
      activeWatches(daemon)
      recentActivity(daemon?.activity ?? [])
    }
  }

  private func overviewMetrics(columns: Int, daemon: Snapshot.Daemon?) -> some View {
    let items = Array(repeating: GridItem(.flexible(), spacing: 14), count: columns)
    return LazyVGrid(columns: items, spacing: 14) {
      daemonMetric(daemon)
      senseMetric(model.snapshot?.sense)
      watchesMetric(daemon)
      connectedAgentsMetric
    }
  }

  private func daemonMetric(_ daemon: Snapshot.Daemon?) -> some View {
    metric("Daemon", value: t(daemon == nil ? "Offline" : "Running"), icon: "waveform.path.ecg",
           tint: daemon == nil ? .orange : .green) {
      if let pid = daemon?.pid {
        let detail = "PID " + String(pid) + "\nv" + (daemon?.version ?? version)
        Text(detail)
      }
    }
  }

  private func senseMetric(_ sense: Snapshot.Permissions?) -> some View {
    let status = sense == nil ? "Offline" : (sense?.ocrReady == true ? "OCR ready" : "OCR on demand")
    let screen = t("Screen Recording") + " · " + t(model.screenGranted ? "Granted" : "Not granted")
    let accessibility = t("Accessibility") + " · " + t(model.axGranted ? "Granted" : "Not granted")
    return metric("FurinSense", value: t(status), icon: "viewfinder", tint: sense == nil ? .orange : .blue) {
      HStack(spacing: 5) {
        Image(systemName: "display").foregroundStyle(model.screenGranted ? Color.green : .orange)
        Image(systemName: "accessibility").foregroundStyle(model.axGranted ? Color.green : .orange)
      }.help(screen + "\n" + accessibility)
    }
  }

  private func watchesMetric(_ daemon: Snapshot.Daemon?) -> some View {
    let count = daemon.map { String($0.jobs.count) } ?? "—"
    let matches = daemon?.matches.map { String($0) } ?? "—"
    return metric("Active watches", value: count, icon: "waveform", tint: .indigo) {
      Text(t("Recorded matches") + " " + matches)
    }
  }

  private var connectedAgentsMetric: some View {
    Button { model.page = .setup } label: {
      metric("Connected agents", value: model.skills.isEmpty ? "— / 8" : "\(model.connectedCount) / 8",
             icon: "point.3.connected.trianglepath.dotted", tint: .teal) {
        Text(t("Manage") + " ›")
      }
    }.buttonStyle(.plain)
  }

  private func activeWatches(_ daemon: Snapshot.Daemon?) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      Text(t("Active watches")).font(.headline)
      if let jobs = daemon?.jobs, !jobs.isEmpty {
        ForEach(jobs) { job in
          Hairline()
          watchRow(job)
        }
      } else {
        Label(t(daemon == nil ? "Start the daemon to see active watches." : "Watch a file or API to see its progress here."), systemImage: "waveform")
        Button(t("Copy example command")) { model.copy(example) }
      }
    }.panel()
  }

  private func watchRow(_ job: WatchRow) -> some View {
    let deadline = t("Deadline") + " " + job.due.formatted()
    let caption = t(job.state) + " · " + deadline + " · " + job.id
    return HStack {
      VStack(alignment: .leading) {
        Text(job.probe + " · " + (job.target ?? job.id)).bold().textSelection(.enabled)
        Text(job.condition).font(.body.monospaced()).textSelection(.enabled)
        Text(caption).font(.caption)
      }
      Spacer()
      Button(t("Cancel")) { model.perform(["cancel", job.id], success: "Watch cancelled.") }
    }
  }

  private func recentActivity(_ rows: [Activity]) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(t("Recent activity")).font(.headline)
      if !rows.isEmpty {
        ForEach(rows.prefix(10)) { row in
          Hairline()
          activityRow(row)
        }
      } else { Text(t("No observations or events yet.")).foregroundStyle(.secondary) }
    }.panel()
  }

  private func activityRow(_ row: Activity) -> some View {
    HStack(alignment: .top) {
      Text(row.date, style: .time).monospacedDigit().foregroundStyle(.secondary)
      Circle().fill(row.kind == "matched" ? Color.green : Color.secondary.opacity(0.5)).frame(width: 6, height: 6).padding(.top, 5)
      VStack(alignment: .leading) {
        Text(t(row.kind) + " · " + (row.target ?? row.job)).textSelection(.enabled)
        Text((row.summary ?? "") + " · " + row.job).font(.caption).foregroundStyle(.secondary)
      }
    }
    .padding(.vertical, 10)
  }
  private var languagePicker: some View {
    Picker(t("Language"), selection: $model.language) {
      Text(t("Follow system")).tag(InterfaceLanguage.system)
      Text("简体中文").tag(InterfaceLanguage.simplifiedChinese)
      Text("English").tag(InterfaceLanguage.english)
    }.pickerStyle(.menu).labelsHidden().frame(width: 150)
  }
  private func group<Content: View>(_ name: String, @ViewBuilder content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(t(name)).font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary).padding(.leading, 3)
      VStack(alignment: .leading, spacing: 0) { content() }.panel(vertical: 5)
    }
  }
  private func row<Control: View>(_ title: String, subtitle: String? = nil, @ViewBuilder control: () -> Control) -> some View {
    HStack(spacing: 14) {
      VStack(alignment: .leading, spacing: 3) {
        Text(t(title))
        if let subtitle { Text(subtitle).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
      }
      Spacer(minLength: 6)
      control()
    }.frame(minHeight: 46)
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
    }.frame(minHeight: 48)
  }
  private var permissions: some View {
    VStack(alignment: .leading, spacing: 0) {
      permission("Screen Recording", model.screenGranted, "Privacy_ScreenCapture")
      if !model.screenGranted {
        Text(t("If access is already on after an upgrade, remove the old app with −, add this copy with +, then click Refresh."))
          .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true).padding(.bottom, 8)
      }
      Hairline()
      permission("Accessibility", model.axGranted, "Privacy_Accessibility")
    }
  }
  private var cli: some View {
    row("Command line tool", subtitle: "~/.local/bin/furin") {
      state(model.cliInstalled ? "Installed" : "Not installed", model.cliInstalled ? .good : .attention)
      Button(t(model.cliInstalled ? "Reinstall" : "Install")) {
        model.perform(["cli", "install"], success: "CLI linked at ~/.local/bin/furin.")
      }.actionStyle(!model.cliInstalled)
    }
  }
  private var setup: some View {
    Group {
      group("Permissions and CLI") { permissions; Hairline(); cli }
      group("Agent integration") {
        integrations
        Button(t("Copy MCP JSON")) { model.perform(["mcp","install","--target","json"],success:"MCP configuration copied.",copyJSON:true) }
          .padding(.top, 14)
      }
      group("Chrome extension") {
        row("Chrome extension", subtitle: t(model.snapshot?.chromeHost == true ? "Chrome host registered" : "Chrome host not registered")) { extensionButton }
      }
    }.disabled(model.working)
  }
  private var integrations: some View {
    ForEach(AgentBrand.allCases, id: \.self) { brand in
      let skill = model.skills[brand.rawValue]
      let server = model.servers[brand.rawValue]
      let detected = skill?.detected == true || server?.detected == true
      HStack(alignment: .center, spacing: 12) {
        brand.icon
        VStack(alignment: .leading, spacing: 5) {
          Text(t(brand.title)).font(.headline)
          if brand == .pi { Text(t("Pi uses the Skill and CLI.")).font(.caption).foregroundStyle(.secondary) }
          if brand == .cursor { Text(t("Also supports Grok Build.")).font(.caption).foregroundStyle(.secondary) }
          if brand != .pi && brand != .cursor, let skill {
            let directory = URL(fileURLWithPath: skill.path).deletingLastPathComponent().deletingLastPathComponent()
            Text((directory.path as NSString).abbreviatingWithTildeInPath).font(.caption).foregroundStyle(.secondary)
              .lineLimit(2).truncationMode(.middle).help(directory.path)
          }
        }
        Spacer(minLength: 4)
        VStack(alignment: .trailing, spacing: 6) {
          state(detected ? "Detected" : "Not detected", detected ? .good : .idle)
          if let skill { integration(skill, kind: "skill") }
          if let server { integration(server, kind: "mcp") }
        }.frame(maxWidth: 232)
      }.padding(.vertical, 13)
      Hairline()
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
    return VStack(alignment: .leading, spacing: 0) {
      service("Daemon", "sh.furin.daemon", agents?.installed, agents?.loaded)
      Hairline()
      service("Sense service", "sh.furin.sense", agents?.sense.installed, agents?.sense.loaded)
      Hairline()
      HStack(spacing: 8) {
        Text(t("Services keep running after you quit Furin.")).font(.caption).foregroundStyle(.secondary)
        Spacer()
        Button(t(agents?.installed == true ? "Reinstall & Enable" : "Install & Enable")) { model.perform(["service","install"],success:"Background services enabled.") }
        Button(t("Disable & Uninstall")) { model.perform(["service","uninstall"],success:"Background services removed.") }
      }.frame(minHeight: 48)
    }.disabled(model.working)
  }
  private func service(_ name: String, _ id: String, _ installed: Bool?, _ loaded: Bool?) -> some View {
    row(name, subtitle: id) {
      state(loaded == true ? "Running" : installed == true ? "Installed, stopped" : installed == nil ? "Unavailable" : "Not installed", loaded == true ? .good : .attention)
    }
  }
  private var settings: some View {
    Group {
      group("General") {
        row("Language") { languagePicker }; Hairline()
        row("Show icon in Dock") {
          Toggle(t("Show icon in Dock"), isOn: $model.showInDock).toggleStyle(.switch).labelsHidden()
        }; Hairline()
        row("Setup guide") { Button(t("Reopen")) { model.guideStep = 0 } }
      }
      group("Background services") { services }
      group("Data and CLI") {
        row("Data and logs", subtitle: (model.stateDir.path as NSString).abbreviatingWithTildeInPath + " · furin.sock · state.db") {
          Button(t("Open in Finder")) { model.showData() }
        }; Hairline()
        cli
      }
      group("About & Updates") { UpdateDetails(model: model) }.id("updates")
    }
  }
  private var appIcon: some View {
    Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 72, height: 72)
  }
  private var extensionButton: some View {
    Button(t("Show Chrome Extension in Finder")) { model.showExtension() }
  }
  private var about: some View {
    VStack(spacing: 24) {
      VStack(spacing: 8) {
        appIcon
        Text("Furin").font(.system(size: 28, weight: .semibold))
        Text(t("Version") + " " + version).font(.callout).foregroundStyle(.secondary)
        Text(t("Silent until the wind moves.")).foregroundStyle(.secondary)
      }.frame(maxWidth: .infinity).padding(.vertical, 12)
      VStack(spacing: 0) {
        row("License") { Text(t("MIT License")).foregroundStyle(.secondary) }
        Hairline()
        row("Repository") { Link("yflu0/furin", destination: URL(string:"https://github.com/yflu0/furin")!) }
        Hairline()
        Text(t("Product names and logos are trademarks of their respective owners."))
          .font(.caption).foregroundStyle(.secondary).padding(.top, 14).frame(maxWidth: .infinity, alignment: .leading)
      }.panel()
    }
  }
  private func guide(_ step: Int) -> some View {
    let steps = ["Welcome to Furin","CLI and background services","Privacy permissions","Connect your agents","Try Furin"]
    return VStack(alignment: .leading, spacing: 16) {
      HStack {
        Text("\(step+1) / 5").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
        Spacer()
        Button(t("Refresh")) { Task { await refresh(permissions: true) } }.disabled(model.refreshing)
        Button(t("Skip")) { model.finishGuide() }
      }
      Text(t(steps[step])).font(.largeTitle.weight(.semibold))
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          switch step {
          case 0:
            appIcon
            Text(t("Let Furin watch locally at zero tokens and wake your session when the state changes."))
            HStack { Text(t("Language")); languagePicker }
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
    }.padding(.horizontal, 36).padding(.top, 44).padding(.bottom, 28).disabled(model.working)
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
    }.frame(width: 32, height: 32).accessibilityHidden(true)
  }
}
