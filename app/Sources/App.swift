// The app's shell (RL-06, ADR 0040): starts the bundled engine, shows its console in a window,
// offers the native folder picker, and quits the engine with the window.
//
// Built by `scripts/app` with `swiftc`; there is no Xcode project.

import AppKit
import WebKit

@main
@MainActor
final class App: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    /// The product's name, from the bundle (`scripts/app` writes it from `dj_core::PRODUCT_NAME`).
    static var name: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "dj"
    }

    /// The personal build (`scripts/app --personal`, ADR 0024): never distributed.
    static var personal: Bool {
        (Bundle.main.object(forInfoDictionaryKey: "DJBuildKind") as? String) == "personal"
    }

    private static var delegate: App?
    private let engine = Engine()
    private var console: Console?
    private var licences: NSWindow?
    private var terminating = false
    private var signalSources: [DispatchSourceSignal] = []
    private let updates = Updates()
    private let licence = Licence()

    static func main() {
        let app = NSApplication.shared
        let delegate = App()
        App.delegate = delegate
        app.delegate = delegate
        app.setActivationPolicy(.regular)
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = makeMenu()
        let console = Console()
        self.console = console
        console.onClose = { NSApp.terminate(nil) }
        console.pickFolder = { [weak self] done in self?.runFolderPanel(done) }
        console.window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        engine.onReady = { [weak self] endpoint in self?.engineReady(endpoint) }
        engine.onDied = { [weak self] reason, lines in self?.engineDied(reason, lines) }
        // SIGTERM (a logout, `kill`) quits the way the menu does: the engine is stopped first.
        for sig in [SIGTERM, SIGINT] {
            signal(sig, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: sig, queue: .global())
            source.setEventHandler { @Sendable in
                onMain {
                    // A modal panel would hold the quit back: close it first.
                    if NSApp.modalWindow != nil { NSApp.abortModal() }
                    later(0) { NSApp.terminate(nil) }
                }
            }
            source.resume()
            signalSources.append(source)
        }
        updates.start()
        engine.start()
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if !terminating {
            terminating = true
            console?.showMessage("Stopping…")
        }
        if case .idle = engine.state { return .terminateNow }
        // Asked again while stopping (a second quit): answered when the engine is gone too.
        engine.stop { NSApp.reply(toApplicationShouldTerminate: true) }
        return .terminateLater
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    // MARK: - The engine

    private func engineReady(_ endpoint: EngineEndpoint) {
        console?.open(endpoint)
        if Licence.checked {
            licence.refresh(endpoint) { [weak self] summary in
                self?.engine.note("licence: \(summary?.line ?? "the engine did not say")")
                // The app's own check (`scripts/app-check`): this file is added as if chosen in
                // the panel from the menu.
                if let file = ProcessInfo.processInfo.environment["DJ_APP_TEST_LICENCE_FILE"], !file.isEmpty {
                    self?.addLicence(URL(fileURLWithPath: file), endpoint, alert: false)
                }
            }
        }
        // The app's own check (`scripts/app-check`): the native panel opens on this folder and
        // is answered as if the person pressed Open, then the folder goes to the engine.
        if let folder = ProcessInfo.processInfo.environment["DJ_APP_TEST_PANEL_FOLDER"], !folder.isEmpty {
            later(1) { [weak self] in self?.chooseMusic(nil) }
        }
    }

    private func engineDied(_ reason: String, _ lines: [String]) {
        guard !terminating, let console else { return }
        console.showMessage("The music engine stopped.")
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "The music engine stopped"
        let tail = lines.suffix(8).joined(separator: "\n")
        alert.informativeText =
            "\(reason) The set is saved every second: Restart continues it."
            + (tail.isEmpty ? "" : "\n\nLast lines of its log:\n\(tail)")
        alert.addButton(withTitle: "Restart")
        alert.addButton(withTitle: "Quit")
        alert.beginSheetModal(for: console.window) { [weak self] response in
            MainActor.assumeIsolated {
                if response == .alertFirstButtonReturn {
                    console.showMessage("Starting…")
                    self?.engine.start(resume: true)
                } else {
                    NSApp.terminate(nil)
                }
            }
        }
    }

    // MARK: - The folder picker

    /// The native open panel. A folder chosen here is the person's choice, which macOS honours
    /// for the app (and the engine it started) without a privacy prompt.
    private func runFolderPanel(_ done: @escaping (URL?) -> Void) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.message = "Choose a folder of music for \(App.name)"
        panel.prompt = "Play"
        let test = ProcessInfo.processInfo.environment["DJ_APP_TEST_PANEL_FOLDER"]
        if let test, !test.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: test, isDirectory: true)
            // What pressing Open with nothing selected does: the folder shown is chosen.
            later(1.5) { NSApp.stopModal(withCode: .OK) }
        } else {
            panel.directoryURL = FileManager.default.urls(for: .musicDirectory, in: .userDomainMask).first
        }
        // Out of the caller's stack (a WebKit callback), then modal for the app. A run-loop
        // timer, not the main dispatch queue: a block on that queue would hold it for as long
        // as the panel is open, and nothing else queued there (signals, the engine's output)
        // would run.
        later(0) {
            NSApp.activate()
            let answer = panel.runModal()
            done(answer == .OK ? panel.urls.first : nil)
        }
    }

    /// File > Choose Music Folder…: the panel, then the folder to the engine.
    @objc func chooseMusic(_ sender: Any?) {
        guard case .ready(let endpoint) = engine.state else { return }
        runFolderPanel { url in
            guard let url else { return }
            var request = URLRequest(url: endpoint.origin.appendingPathComponent("v1/library/folder"))
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.setValue("Bearer \(endpoint.token)", forHTTPHeaderField: "Authorization")
            request.httpBody = try? JSONSerialization.data(withJSONObject: ["folder": url.path])
            URLSession.shared.dataTask(with: request).resume()
        }
    }

    // MARK: - The licence

    /// App menu > Add Licence File… (a build with the licence check only): the file panel, then
    /// the file to the engine, which verifies it; the answer in an alert.
    @objc func addLicenceFile(_ sender: Any?) {
        guard case .ready(let endpoint) = engine.state else { return }
        let panel = Licence.panel()
        later(0) { [weak self] in
            NSApp.activate()
            guard panel.runModal() == .OK, let url = panel.urls.first else { return }
            self?.addLicence(url, endpoint, alert: true)
        }
    }

    private func addLicence(_ url: URL, _ endpoint: EngineEndpoint, alert: Bool) {
        licence.add(url, to: endpoint) { [weak self] accepted, message in
            guard let self else { return }
            let line = self.licence.summary?.line ?? ""
            self.engine.note("licence file \(accepted ? "accepted" : "refused"): \(message)")
            self.engine.note("licence: \(line)")
            guard alert, let window = self.console?.window else { return }
            let a = NSAlert()
            a.alertStyle = accepted ? .informational : .warning
            a.messageText = accepted ? "Licence added" : "The licence file was not added"
            a.informativeText = "\(message.prefix(1).uppercased())\(message.dropFirst()).\n\n\(line)"
            a.beginSheetModal(for: window, completionHandler: nil)
        }
    }

    // MARK: - Menu actions

    @objc func openDisplay(_ sender: Any?) {
        console?.openDisplay()
    }

    @objc func showLicences(_ sender: Any?) {
        if let licences {
            licences.makeKeyAndOrderFront(nil)
            return
        }
        let text: String
        if let url = Bundle.main.url(forResource: "THIRD-PARTY-NOTICES", withExtension: nil),
            let notices = try? String(contentsOf: url, encoding: .utf8)
        {
            text = notices
        } else {
            text = "The notices are missing from this build."
        }
        let frame = NSRect(x: 0, y: 0, width: 760, height: 640)
        let scroll = NSTextView.scrollableTextView()
        scroll.frame = frame
        if let view = scroll.documentView as? NSTextView {
            view.isEditable = false
            view.font = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)
            view.string = text
        }
        let w = NSWindow(
            contentRect: frame, styleMask: [.titled, .closable, .resizable, .miniaturizable],
            backing: .buffered, defer: false)
        w.title = "Licences"
        w.isReleasedWhenClosed = false
        w.contentView = scroll
        w.center()
        w.makeKeyAndOrderFront(nil)
        licences = w
    }

    @objc func showAbout(_ sender: Any?) {
        let info = Bundle.main.infoDictionary ?? [:]
        let version = info["CFBundleShortVersionString"] as? String ?? "?"
        let build = info["CFBundleVersion"] as? String ?? "?"
        let commit = info["DJBuildCommit"] as? String ?? "?"
        var credits = "Build \(build) (\(commit))."
        if App.personal {
            credits += "\nPersonal build — not for distribution. It may use research-only models."
        }
        if Licence.checked, let line = licence.summary?.line, !line.isEmpty {
            credits += "\n\(line)"
        }
        NSApp.orderFrontStandardAboutPanel(options: [
            .applicationName: App.name,
            .applicationVersion: version,
            .version: "",
            .credits: NSAttributedString(
                string: credits,
                attributes: [.font: NSFont.systemFont(ofSize: 11), .foregroundColor: NSColor.secondaryLabelColor]),
        ])
    }

    @objc func checkForUpdates(_ sender: Any?) {
        updates.check()
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(checkForUpdates(_:)): return updates.enabled
        case #selector(chooseMusic(_:)), #selector(openDisplay(_:)), #selector(addLicenceFile(_:)):
            if case .ready = engine.state { return true }
            return false
        default: return true
        }
    }

    // MARK: - The menu

    private func makeMenu() -> NSMenu {
        let main = NSMenu()
        let name = App.name

        let appMenu = NSMenu(title: name)
        appMenu.addItem(item("About \(name)", #selector(showAbout(_:))))
        appMenu.addItem(item("Check for Updates…", #selector(checkForUpdates(_:))))
        // Nothing about licences in a build without the check (every build by default).
        if Licence.checked {
            appMenu.addItem(item("Add Licence File…", #selector(addLicenceFile(_:))))
        }
        appMenu.addItem(.separator())
        appMenu.addItem(item("Hide \(name)", #selector(NSApplication.hide(_:)), "h", target: NSApp))
        let others = item(
            "Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h", target: NSApp)
        others.keyEquivalentModifierMask = [.command, .option]
        appMenu.addItem(others)
        appMenu.addItem(item("Show All", #selector(NSApplication.unhideAllApplications(_:)), target: NSApp))
        appMenu.addItem(.separator())
        appMenu.addItem(item("Quit \(name)", #selector(NSApplication.terminate(_:)), "q", target: NSApp))
        main.addItem(submenu(appMenu))

        let file = NSMenu(title: "File")
        file.addItem(item("Choose Music Folder…", #selector(chooseMusic(_:)), "o"))
        let display = item("Open Display", #selector(openDisplay(_:)), "d")
        display.keyEquivalentModifierMask = [.command, .shift]
        file.addItem(display)
        file.addItem(.separator())
        file.addItem(NSMenuItem(title: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w"))
        main.addItem(submenu(file))

        // The standard editing commands, so text fields in the console take ⌘C and ⌘V.
        let edit = NSMenu(title: "Edit")
        edit.addItem(NSMenuItem(title: "Undo", action: Selector(("undo:")), keyEquivalent: "z"))
        let redo = NSMenuItem(title: "Redo", action: Selector(("redo:")), keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.command, .shift]
        edit.addItem(redo)
        edit.addItem(.separator())
        edit.addItem(NSMenuItem(title: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x"))
        edit.addItem(NSMenuItem(title: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c"))
        edit.addItem(NSMenuItem(title: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v"))
        edit.addItem(NSMenuItem(title: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a"))
        main.addItem(submenu(edit))

        let view = NSMenu(title: "View")
        let full = NSMenuItem(
            title: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
        full.keyEquivalentModifierMask = [.command, .control]
        view.addItem(full)
        main.addItem(submenu(view))

        let window = NSMenu(title: "Window")
        window.addItem(NSMenuItem(title: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m"))
        window.addItem(NSMenuItem(title: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: ""))
        main.addItem(submenu(window))
        NSApp.windowsMenu = window

        let help = NSMenu(title: "Help")
        help.addItem(item("Licences", #selector(showLicences(_:))))
        main.addItem(submenu(help))
        NSApp.helpMenu = help
        return main
    }

    private func item(_ title: String, _ action: Selector, _ key: String = "", target: AnyObject? = nil) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.target = target ?? self
        return item
    }

    private func submenu(_ menu: NSMenu) -> NSMenuItem {
        let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
        item.submenu = menu
        return item
    }
}

// Work for the main thread goes through the main run loop in its common modes, never through
// the main dispatch queue: a block on that queue (one of Sparkle's, a signal's) can open a
// nested run loop (a modal panel, the wait before quitting), and the queue runs nothing else
// until that block returns. Found twice: the folder panel and an update's quit both hung.

/// Runs `body` on the main thread soon, in every run-loop mode.
func onMain(_ body: @escaping @MainActor () -> Void) {
    let main = CFRunLoopGetMain()
    CFRunLoopPerformBlock(main, CFRunLoopMode.commonModes.rawValue) {
        MainActor.assumeIsolated { body() }
    }
    CFRunLoopWakeUp(main)
}

/// Runs `body` on the main run loop after `seconds`, in every run-loop mode (a modal panel's
/// too).
@MainActor
func later(_ seconds: TimeInterval, _ body: @escaping @MainActor () -> Void) {
    let timer = Timer(timeInterval: seconds, repeats: false) { _ in
        MainActor.assumeIsolated { body() }
    }
    RunLoop.main.add(timer, forMode: .common)
}
