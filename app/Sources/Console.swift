// The console in a window (RL-06, ADR 0040): a WKWebView on the engine's own address, the
// token handed to the page in memory, the native folder picker offered to the page, and the
// room display in a second window.

import AppKit
import WebKit

/// The name of the page's message handler (`ui/src/host/shell.ts`).
private let bridgeName = "djShell"

@MainActor
final class Console: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandlerWithReply,
    NSWindowDelegate
{
    let window: NSWindow
    private let web: WKWebView
    private var endpoint: EngineEndpoint?
    private var display: NSWindow?
    private var displayWeb: WKWebView?
    /// Called when the person closes the console's window: the app quits.
    var onClose: (() -> Void)?
    /// Called with the folder the person chose in the open panel from the menu.
    var pickFolder: ((@escaping (URL?) -> Void) -> Void)?

    override init() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .default()
        let frame = NSRect(x: 0, y: 0, width: 1440, height: 900)
        web = WKWebView(frame: frame, configuration: config)
        window = NSWindow(
            contentRect: frame,
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        super.init()
        config.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: bridgeName)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.allowsBackForwardNavigationGestures = false
        window.title = App.name
        window.contentView = web
        window.minSize = NSSize(width: 900, height: 600)
        window.delegate = self
        window.tabbingMode = .disallowed
        window.setFrameAutosaveName("Console")
        if !window.setFrameUsingName("Console") { window.center() }
        showMessage("Starting…")
    }

    /// Shows a plain message in the window, in place of the console.
    func showMessage(_ text: String) {
        let escaped = text.replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
        web.loadHTMLString(
            """
            <!doctype html><html><body style="margin:0;height:100vh;display:grid;place-items:center;
            background:#0b0d10;color:#c9ced6;font:15px -apple-system,system-ui">\(escaped)</body></html>
            """, baseURL: nil)
    }

    /// Opens the console of an engine that is ready. Its token goes into the page's session
    /// storage before any of the page's own scripts run, on the engine's origin only.
    func open(_ endpoint: EngineEndpoint) {
        self.endpoint = endpoint
        let ucc = web.configuration.userContentController
        ucc.removeAllUserScripts()
        let origin = jsString("http://127.0.0.1:\(endpoint.port)")
        let script = """
            if (location.origin === \(origin)) {
              try { sessionStorage.setItem("dj.api.token", \(jsString(endpoint.token))); } catch (e) {}
            }
            """
        ucc.addUserScript(
            WKUserScript(source: script, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        web.load(URLRequest(url: endpoint.origin.appendingPathComponent("/")))
        if let displayWeb {
            displayWeb.load(URLRequest(url: displayURL(endpoint)))
        }
    }

    /// Opens the room display in its own window (or brings it forward), on another screen when
    /// there is one.
    func openDisplay() {
        guard let endpoint else { return }
        if let display {
            display.makeKeyAndOrderFront(nil)
            return
        }
        let w = makeDisplayWindow(configuration: web.configuration)
        w.web.load(URLRequest(url: displayURL(endpoint)))
    }

    private func displayURL(_ endpoint: EngineEndpoint) -> URL {
        URL(string: "\(endpoint.origin.absoluteString)/#/display") ?? endpoint.origin
    }

    private func makeDisplayWindow(configuration: WKWebViewConfiguration) -> (window: NSWindow, web: WKWebView) {
        let screen = NSScreen.screens.first(where: { $0 != window.screen }) ?? window.screen ?? NSScreen.main
        let visible = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 720)
        let size = NSSize(width: min(1280, visible.width), height: min(720, visible.height))
        let frame = NSRect(
            x: visible.midX - size.width / 2, y: visible.midY - size.height / 2,
            width: size.width, height: size.height)
        let w = NSWindow(
            contentRect: frame, styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        w.title = "\(App.name) display"
        w.isReleasedWhenClosed = false
        w.collectionBehavior.insert(.fullScreenPrimary)
        let v = WKWebView(frame: frame, configuration: configuration)
        v.navigationDelegate = self
        v.uiDelegate = self
        w.contentView = v
        w.delegate = self
        w.makeKeyAndOrderFront(nil)
        display = w
        displayWeb = v
        return (w, v)
    }

    // MARK: - Only the engine's pages

    private func isEngine(_ url: URL?) -> Bool {
        guard let url, let endpoint else { return false }
        return url.scheme == "http" && url.host == "127.0.0.1" && url.port == endpoint.port
    }

    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
    ) {
        let url = action.request.url
        if url?.scheme == "about" || isEngine(url) {
            decisionHandler(.allow)
            return
        }
        // Anything else (a link in the notices, say) opens in the person's browser.
        if let url, ["http", "https", "mailto"].contains(url.scheme ?? "") {
            NSWorkspace.shared.open(url)
        }
        decisionHandler(.cancel)
    }

    func webView(
        _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
        for action: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        guard let url = action.request.url else { return nil }
        guard isEngine(url) else {
            if ["http", "https"].contains(url.scheme ?? "") { NSWorkspace.shared.open(url) }
            return nil
        }
        // The console's "Open display" (`window.open`): one display window, reused.
        if let display, let displayWeb {
            displayWeb.load(action.request)
            display.makeKeyAndOrderFront(nil)
            return nil
        }
        return makeDisplayWindow(configuration: configuration).web
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        webView.reload()
    }

    func webView(
        _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor () -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.runModal()
        completionHandler()
    }

    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (Bool) -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")
        completionHandler(alert.runModal() == .alertFirstButtonReturn)
    }

    /// `<input type="file">` in the console (Health's licence file): the system's open panel.
    func webView(
        _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor ([URL]?) -> Void
    ) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        // Out of WebKit's callback, as the folder panel is.
        later(0) { completionHandler(panel.runModal() == .OK ? panel.urls : nil) }
    }

    // MARK: - The page's requests

    func userContentController(
        _ userContentController: WKUserContentController, didReceive message: WKScriptMessage,
        replyHandler: @escaping @MainActor (Any?, String?) -> Void
    ) {
        // Only the engine's own console, in its main frame, may ask.
        guard message.frameInfo.isMainFrame, isEngine(message.frameInfo.request.url),
            let body = message.body as? [String: Any], let op = body["op"] as? String
        else {
            replyHandler(nil, "not allowed")
            return
        }
        switch op {
        case "pickFolder":
            guard let pickFolder else {
                replyHandler(nil, "no picker")
                return
            }
            pickFolder { url in replyHandler(url?.path, nil) }
        default:
            replyHandler(nil, "unknown request")
        }
    }

    // MARK: - Windows

    func windowWillClose(_ notification: Notification) {
        guard let closing = notification.object as? NSWindow else { return }
        if closing == display {
            display = nil
            displayWeb = nil
        } else if closing == window {
            onClose?()
        }
    }
}

/// `s` as a JavaScript string literal.
private func jsString(_ s: String) -> String {
    let data = (try? JSONSerialization.data(withJSONObject: [s])) ?? Data("[\"\"]".utf8)
    let array = String(decoding: data, as: UTF8.self)
    return String(array.dropFirst().dropLast())
}
