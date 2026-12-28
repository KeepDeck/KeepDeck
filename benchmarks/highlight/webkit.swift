import AppKit
import WebKit

// One ephemeral, offscreen WebContent process per run. No network or file URL.
NSApplication.shared.setActivationPolicy(.prohibited)
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 900, height: 720), configuration: config)
let script = String(decoding: FileHandle.standardInput.readDataToEndOfFile(), as: UTF8.self)
let probe = "return JSON.stringify({userAgent:navigator.userAgent, wasm:typeof WebAssembly, worker:typeof Worker})"
class Runner: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.callAsyncJavaScript(script.isEmpty ? probe : script, arguments: [:], in: nil, in: .page) { result in
            switch result {
            case .success(let output):
                print(output)
                exit(0)
            case .failure(let error):
                fputs("\((error as NSError).userInfo)\n", stderr)
                exit(1)
            }
        }
    }
}
let runner = Runner()
view.navigationDelegate = runner
view.loadHTMLString("<!doctype html><meta charset=utf-8><body>", baseURL: nil)
RunLoop.main.run()
