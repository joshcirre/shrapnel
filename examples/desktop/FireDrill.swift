// This window runs the exact offline player. All incident decisions stay in .shr.
import AppKit
import WebKit

@main @MainActor
final class FireDrill: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKDownloadDelegate, WKUIDelegate {
    static func main() {
        let app = NSApplication.shared
        let delegate = FireDrill()
        app.delegate = delegate
        app.setActivationPolicy(delegate.checking ? .prohibited : .regular)
        withExtendedLifetime(delegate) { app.run() }
    }

    let checking = CommandLine.arguments.contains("--check")
    let page = Bundle.main.url(forResource: "index", withExtension: "html")!
    var window: NSWindow!
    var view: WKWebView!
    private var reloading = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        let config = WKWebViewConfiguration()
        if checking { config.websiteDataStore = .nonPersistent() }
        view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1180, height: 820), configuration: config)
        view.navigationDelegate = self
        view.uiDelegate = self
        window = NSWindow(contentRect: view.frame, styleMask: [.titled, .closable, .resizable, .miniaturizable],
                          backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.title = "Fire Drill"
        window.contentMinSize = NSSize(width: 410, height: 520)
        window.contentView = view
        if checking {
            DispatchQueue.main.asyncAfter(deadline: .now() + 20) { self.fail("Timed out starting the offline player") }
        } else {
            installMenu()
            window.center()
            window.setFrameAutosaveName("FireDrill")
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
        view.loadFileURL(page, allowingReadAccessTo: page)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func installMenu() {
        let bar = NSMenu()
        func menu(_ name: String) -> NSMenu {
            let item = bar.addItem(withTitle: name, action: nil, keyEquivalent: "")
            let menu = NSMenu(title: name)
            item.submenu = menu
            return menu
        }
        let app = menu("Fire Drill")
        app.addItem(withTitle: "About Fire Drill", action: #selector(NSApp.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(.separator())
        app.addItem(withTitle: "Hide Fire Drill", action: #selector(NSApp.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: "Quit Fire Drill", action: #selector(NSApp.terminate(_:)), keyEquivalent: "q")
        let edit = menu("Edit")
        for (label, action, key) in [("Undo","undo:","z"), ("Cut","cut:","x"), ("Copy","copy:","c"),
                                     ("Paste","paste:","v"), ("Select All","selectAll:","a")] {
            edit.addItem(withTitle: label, action: NSSelectorFromString(action), keyEquivalent: key)
        }
        let windows = menu("Window")
        windows.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        NSApp.mainMenu = bar
    }

    // No localhost server, arbitrary web navigation, or native JavaScript message handlers.
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { return decisionHandler(.cancel) }
        if action.shouldPerformDownload && url.scheme == "blob" && !checking {
            return decisionHandler(.download)
        }
        decisionHandler(url.isFileURL && url.standardizedFileURL.path == page.standardizedFileURL.path ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse,
                  suggestedFilename: String, completionHandler: @escaping (URL?) -> Void) {
        guard ["html", "json"].contains((suggestedFilename as NSString).pathExtension) else {
            return completionHandler(nil)
        }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = (suggestedFilename as NSString).lastPathComponent
        panel.beginSheetModal(for: window) { completionHandler($0 == .OK ? panel.url : nil) }
    }

    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        guard !checking && frame.isMainFrame else { return completionHandler(nil) }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.beginSheetModal(for: window) { completionHandler($0 == .OK ? panel.urls : nil) }
    }

    func fail(_ reason: String) -> Never {
        FileHandle.standardError.write(Data((reason + "\n").utf8))
        exit(1)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if checking { checkPlayer() }
    }

    // Exercise the bundled interpreter in WebKit without opening a window or reusing a player's saves.
    func checkPlayer() {
        view.evaluateJavaScript("""
            (() => {
              const buttons = () => [...document.querySelectorAll('button.choice')];
              if (\(reloading)) {
                if (!document.querySelector('.run-selector')) return 'loading';
                return document.querySelector('.run-selector').innerText.includes('02') &&
                  document.body.innerText.includes('Both customers paid once.') ? 'ok' : 'lost the branch on reload';
              }
              if (!buttons().length) return 'loading';
              const choose = text => buttons().find(b => b.textContent.includes(text)).click();
              buttons()[2].click();
              choose('Send both drafts');
              if (!document.body.innerText.includes('One customer paid twice.')) return 'first outcome missing';
              [...document.querySelectorAll('.metric')].find(m => m.innerText.includes('Duplicate charges')).click();
              choose('Check provider receipts');
              choose('Reconcile by operation ID');
              choose('Send unchanged drafts');
              if (!document.body.innerText.includes('Both customers paid once.')) return 'second outcome missing';
              if (!document.querySelector('.run-selector').innerText.includes('02')) return 'fork missing';
              return 'ok';
            })()
        """) { value, error in
            if let error { self.fail(error.localizedDescription) }
            if value as? String == "loading" {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.checkPlayer() }
                return
            }
            guard value as? String == "ok" else { self.fail(String(describing: value)) }
            if !self.reloading {
                self.reloading = true
                self.view.reload()
                return
            }
            print("Fire Drill · WebKit verified a duplicate charge, rewind, fork, reconciliation and reload.")
            exit(0)
        }
    }
}
