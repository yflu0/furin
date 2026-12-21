import AppKit
import SwiftUI
import Combine

private let reopen = Notification.Name("sh.furin.settings.reopen")

@MainActor
private final class SettingsApp: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuDelegate {
  private let model: SettingsModel
  private let lockPath: String
  init(model: SettingsModel, lockPath: String) {
    self.model = model
    self.lockPath = lockPath
  }
  private var item: NSStatusItem?
  private var window: NSWindow?
  private var polling: Task<Void, Never>?
  private let headline = NSMenuItem()
  private var subscriptions = Set<AnyCancellable>()

  func applicationDidFinishLaunching(_ notification: Notification) {
    DistributedNotificationCenter.default().addObserver(self, selector: #selector(show), name: reopen, object: nil)
    let status = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    let icon = Bundle.main.url(forResource: "menubar-template", withExtension: "svg").flatMap(NSImage.init(contentsOf:))
      ?? NSImage(systemSymbolName: "bell", accessibilityDescription: "Furin")
    icon?.size = NSSize(width: 18, height: 18)
    icon?.isTemplate = true
    status.button?.image = icon
    status.button?.setAccessibilityLabel("Furin")
    item = status
    if let url = Bundle.main.url(forResource: "Furin", withExtension: "icns"), let image = NSImage(contentsOf: url) {
      NSApp.applicationIconImage = image
    }
    model.$language.sink { [weak self] _ in Task { @MainActor in self?.buildMenus() } }.store(in: &subscriptions)
    model.$snapshot.sink { [weak self] _ in Task { @MainActor in self?.updateHeadline() } }.store(in: &subscriptions)
    Publishers.CombineLatest(model.$updateState, model.$installPhase)
      .map(updateMenuTitle).removeDuplicates().sink { [weak self] title in
        guard let self else { return }
        item?.menu?.item(withTag: 1)?.title = model.t(title)
      }.store(in: &subscriptions)
    if ProcessInfo.processInfo.environment["FURIN_UPDATE_FAILED"] == "1" {
      model.showUpdateDetails()
      model.checkForUpdates(afterInstallFailure: true)
    }
    buildMenus()
    show()
  }
  private func buildMenus() {
    guard let status = item else { return }
    headline.menu?.removeItem(headline)
    let menu = NSMenu()
    menu.delegate = self
    menu.addItem(headline)
    add("Open Furin Settings…", #selector(show), to: menu)
    add("Refresh Status", #selector(refreshStatus), to: menu)
    menu.addItem(.separator())
    add(updateMenuTitle(model.updateState, model.installPhase), #selector(checkForUpdates), to: menu).tag = 1
    add("Open Logs Folder", #selector(logs), to: menu)
    let quit = add("Quit Furin", #selector(quitApp), to: menu, key: "q")
    quit.toolTip = model.t("Services keep running after you quit Furin.")
    status.menu = menu
    item = status
    // A main menu also supplies standard editing and window shortcuts to the accessory window.
    let main = NSMenu()
    for (title, commands) in [("Furin", [("Quit Furin", #selector(quitApp), "q")]),
                              ("Edit", [("Copy", #selector(NSText.copy(_:)), "c"), ("Select All", #selector(NSText.selectAll(_:)), "a")]),
                              ("Window", [("Close", #selector(NSWindow.performClose(_:)), "w")])] {
      let submenu = NSMenu(title: model.t(title))
      for (name, action, key) in commands {
        let command = submenu.addItem(withTitle: model.t(name), action: action, keyEquivalent: key)
        if action == #selector(quitApp) { command.target = self }
      }
      main.addItem(withTitle: model.t(title), action: nil, keyEquivalent: "").submenu = submenu
    }
    NSApp.mainMenu = main
    updateHeadline()
  }
  @objc private func checkForUpdates() {
    model.showUpdateDetails()
    show()
    if case .available = model.updateState { return }
    model.checkForUpdates()
  }
  @discardableResult private func add(_ title: String, _ action: Selector, to menu: NSMenu, key: String = "") -> NSMenuItem {
    let row = menu.addItem(withTitle: model.t(title), action: action, keyEquivalent: key)
    row.target = self
    return row
  }
  private func updateHeadline() { headline.title = model.menuStatus }
  private func updateMenuTitle(_ state: UpdateState, _ phase: InstallPhase) -> String {
    switch phase {
    case .downloading: return "Downloading…"
    case .verifying: return "Verifying disk image…"
    case .preparing: return "Preparing installation…"
    default:
      if case .available = state { return "View Available Update…" }
      return state == .checking ? "Checking…" : "Check for Updates…"
    }
  }
  func menuWillOpen(_ menu: NSMenu) {
    Task { await model.refresh(); updateHeadline() }
  }
  @objc private func refreshStatus() { Task { await model.refreshPermissions(); updateHeadline() } }
  @objc private func logs() { if !model.showData() { show() } }
  @objc private func quitApp() {
    if model.beginCleanupExit() {
      // Let SwiftUI finish dispatching the button press before closing its window.
      DispatchQueue.main.async { self.exitAfterCleanup() }
    } else if model.cleanup != .quitting {
      NSApp.terminate(nil)
    }
  }

  private func exitAfterCleanup() -> Never {
    polling?.cancel()
    if let window {
      for sheet in window.sheets { window.endSheet(sheet) }
      window.close()
    }
    model.clearPreferences()
    unlink(lockPath)
    // The cleanup subprocess has finished. AppKit can veto termination with a sheet
    // attached or persist window preferences during teardown. No more work is pending.
    Darwin._exit(EXIT_SUCCESS)
  }
  @objc private func show() {
    guard model.cleanup != .quitting else { return }
    if window == nil {
      let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 920, height: 620),
                       styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
      w.title = "Furin"
      w.titleVisibility = .hidden
      w.titlebarAppearsTransparent = true
      w.titlebarSeparatorStyle = .none
      w.isMovableByWindowBackground = true
      let host = NSHostingController(rootView: SettingsWindow(model: model, quitAfterCleanup: { [weak self] in self?.quitApp() }))
      host.sizingOptions = []
      w.contentViewController = host
      w.minSize = NSSize(width: 800, height: 540)
      w.setContentSize(NSSize(width: 920, height: 620))
      w.isReleasedWhenClosed = false
      w.delegate = self
      w.center()
      window = w
    }
    window?.deminiaturize(nil)
    NSApp.activate(ignoringOtherApps: true)
    window?.makeKeyAndOrderFront(nil)
    startPolling()
  }
  private func startPolling() {
    polling?.cancel()
    polling = Task {
      while !Task.isCancelled {
        await model.refresh()
        if model.guideStep != nil || model.page == .settings { await model.refreshServices() }
        do { try await Task.sleep(for: .seconds(5)) } catch { return }
      }
    }
  }
  private var returnedFromBackground = false
  func applicationDidResignActive(_ notification: Notification) { returnedFromBackground = true }
  func applicationDidBecomeActive(_ notification: Notification) {
    if returnedFromBackground, window?.isVisible == true {
      returnedFromBackground = false
      Task { await model.refreshPermissions() }
    }
  }
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    if model.beginCleanupExit() { exitAfterCleanup() }
    if model.cleanup == .running || model.cleanup == .quitting { return .terminateCancel }
    return model.finishInstallBeforeQuitting() ? .terminateLater : .terminateNow
  }
  func applicationWillTerminate(_ notification: Notification) {
    unlink(lockPath)
  }
  func windowWillClose(_ notification: Notification) { polling?.cancel() }
  func windowDidMiniaturize(_ notification: Notification) { polling?.cancel() }
  func windowDidDeminiaturize(_ notification: Notification) { startPolling() }
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool { show(); return true }
}

// Only GUI launches contend for this lock. A launchd helper can serve alongside the UI.
@_cdecl("FurinRunSettings")
@MainActor public func runSettings() {
  let files = FileManager.default
  guard let account = getpwuid(geteuid()) else { return }
  let login = URL(fileURLWithPath: String(cString: account.pointee.pw_dir), isDirectory: true).resolvingSymlinksInPath()
  let home = ProcessInfo.processInfo.environment["HOME"].map { URL(fileURLWithPath: $0, isDirectory: true).resolvingSymlinksInPath() } ?? login
  let isolated = home.path != login.path
  let prefs = home.appendingPathComponent("Library/Preferences/sh.furin.app.plist")
  let domain = isolated ? prefs.deletingPathExtension().path : "sh.furin.app"
  let defaults = isolated ? UserDefaults(suiteName: domain) : .standard
  guard let defaults else { return }
  let tmp = isolated ? home.appendingPathComponent("tmp") : files.temporaryDirectory
  if isolated {
    guard tmp.resolvingSymlinksInPath().path == tmp.path,
          prefs.resolvingSymlinksInPath().path == prefs.path else { return }
    do { try files.createDirectory(at: tmp, withIntermediateDirectories: true) }
    catch { return }
  }
  let path = tmp.appendingPathComponent("sh.furin.settings.lock").path
  let fd = open(path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
  guard fd >= 0 else { perror("Furin GUI lock"); return }
  defer { close(fd) }
  guard flock(fd, LOCK_EX | LOCK_NB) == 0 else {
    if errno == EWOULDBLOCK {
      DistributedNotificationCenter.default().postNotificationName(reopen, object: nil, userInfo: nil, deliverImmediately: true)
    } else { perror("Furin GUI lock") }
    return
  }
  let app = NSApplication.shared
  let dock = defaults.object(forKey: "showInDock") as? Bool ?? true
  app.setActivationPolicy(dock ? .regular : .accessory)
  let model = SettingsModel(defaults: defaults, preferencesDomain: domain, preferencesFile: prefs)
  let delegate = SettingsApp(model: model, lockPath: path)
  app.delegate = delegate
  withExtendedLifetime(delegate) { app.run() }
}
