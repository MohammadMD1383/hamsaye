import QuickLook
import UIKit
import UserNotifications
import WebKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    var window: UIWindow?
    private let screen = Screen()
    private var grace = UIBackgroundTaskIdentifier.invalid

    func application(_ app: UIApplication, didFinishLaunchingWithOptions o: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let c = UNUserNotificationCenter.current()
        c.delegate = self
        c.requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
        window = UIWindow(frame: UIScreen.main.bounds)
        window?.rootViewController = screen
        window?.makeKeyAndVisible()
        return true
    }

    // iOS stops the app shortly after it leaves the screen. The team's other devices, and couriers,
    // hold what arrives meanwhile, and everything is fetched the moment the app is back.
    func applicationDidEnterBackground(_ app: UIApplication) {
        grace = app.beginBackgroundTask { [weak self] in self?.endGrace() }
    }
    func applicationWillEnterForeground(_ app: UIApplication) {
        endGrace()
        screen.revive()
    }
    private func endGrace() {
        if grace != .invalid { UIApplication.shared.endBackgroundTask(grace) }
        grace = .invalid
    }

    func userNotificationCenter(_ c: UNUserNotificationCenter, didReceive r: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        screen.open(chat: r.notification.request.content.threadIdentifier)
        done()
    }
}

/// The Rust engine, one per process.
enum Engine {
    private static let queue = DispatchQueue(label: "engine")

    static func start(_ done: @escaping (URL?) -> Void) {
        let name = UIDevice.current.name
        queue.async {
            let fm = FileManager.default
            let data = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("engine")
            let docs = fm.urls(for: .documentDirectory, in: .userDomainMask)[0]
            try? fm.createDirectory(at: data, withIntermediateDirectories: true)
            // a restored copy of a device's keys would break its message log
            var d = data
            var v = URLResourceValues()
            v.isExcludedFromBackup = true
            try? d.setResourceValues(v)
            let p = hamsaye_start(data.path, docs.path, name, Locale.preferredLanguages.first ?? "en", { title, body, chat in
                let n = UNMutableNotificationContent()
                n.title = String(cString: title!)
                n.body = String(cString: body!)
                n.threadIdentifier = String(cString: chat!)
                n.sound = .default
                UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: n, trigger: nil))
            }, { path in
                let url = URL(fileURLWithPath: String(cString: path!))
                DispatchQueue.main.async { Preview.shared.show(url) }
                return true
            })
            let url = p.flatMap { URL(string: String(cString: $0)) }
            hamsaye_free(p)
            DispatchQueue.main.async { done(url) }
        }
    }
    static func restart(_ done: @escaping (URL?) -> Void) {
        queue.async { hamsaye_stop() }
        start(done)
    }
    static func wake() { queue.async { hamsaye_wake() } }
}

/// Shows a received file with the system viewer, which can also share and save it.
final class Preview: NSObject, QLPreviewControllerDataSource {
    static let shared = Preview()
    private var url = URL(fileURLWithPath: "/")
    func show(_ u: URL) {
        url = u
        let c = QLPreviewController()
        c.dataSource = self
        let top = (UIApplication.shared.delegate as? AppDelegate)?.window?.rootViewController
        (top?.presentedViewController ?? top)?.present(c, animated: true)
    }
    func numberOfPreviewItems(in c: QLPreviewController) -> Int { 1 }
    func previewController(_ c: QLPreviewController, previewItemAt i: Int) -> QLPreviewItem { url as NSURL }
}

final class Screen: UIViewController, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    private var web: WKWebView!
    private var address: URL?
    private var saved: [WKDownload: URL] = [:]

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(named: "Ground")
        let c = WKWebViewConfiguration()
        c.allowsInlineMediaPlayback = true
        c.mediaTypesRequiringUserActionForPlayback = []
        web = WKWebView(frame: view.bounds, configuration: c)
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.bounces = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.navigationDelegate = self
        web.uiDelegate = self
        web.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(web)
        // the page itself keeps clear of the notch and the home bar; only the keyboard moves it
        NSLayoutConstraint.activate([
            web.topAnchor.constraint(equalTo: view.topAnchor),
            web.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            web.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            web.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        Engine.start { [weak self] in self?.show($0) }
    }

    private func show(_ u: URL?) {
        guard let u else { return }
        address = u
        web.load(URLRequest(url: u))
    }

    /// After a pause iOS may have closed the engine's sockets. If the interface no longer answers, start it afresh.
    func revive() {
        guard let a = address, var c = URLComponents(url: a, resolvingAgainstBaseURL: false) else { return }
        c.path = "/icon.svg"
        var r = URLRequest(url: c.url!)
        r.timeoutInterval = 1.5
        URLSession.shared.dataTask(with: r) { _, reply, _ in
            if reply != nil { return Engine.wake() }
            Engine.restart { [weak self] in self?.show($0) }
        }.resume()
    }

    func open(chat: String, tries: Int = 40) {
        guard tries > 0, chat.allSatisfy({ $0.isLetter || $0.isNumber }) else { return }
        web.evaluateJavaScript("(function(){try{return hamsayeOpen('\(chat)')===true}catch(e){return false}})()") { [weak self] r, _ in
            if (r as? Bool) != true { DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self?.open(chat: chat, tries: tries - 1) } }
        }
    }

    func webView(_ w: WKWebView, decidePolicyFor a: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let u = a.request.url else { return decisionHandler(.cancel) }
        if u.host == "127.0.0.1" && u.port == address?.port { return decisionHandler(a.shouldPerformDownload ? .download : .allow) }
        if ["http", "https", "mailto", "tel"].contains(u.scheme) { UIApplication.shared.open(u) }
        decisionHandler(.cancel)
    }
    func webView(_ w: WKWebView, createWebViewWith c: WKWebViewConfiguration, for a: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let u = a.request.url, ["http", "https", "mailto"].contains(u.scheme) { UIApplication.shared.open(u) }
        return nil
    }
    func webViewWebContentProcessDidTerminate(_ w: WKWebView) { show(address) }

    func webView(_ w: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame f: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        // the system still asks the person the first time
        decisionHandler(origin.host == "127.0.0.1" ? .grant : .deny)
    }

    func webView(_ w: WKWebView, navigationAction: WKNavigationAction, didBecome d: WKDownload) { d.delegate = self }
    func webView(_ w: WKWebView, navigationResponse: WKNavigationResponse, didBecome d: WKDownload) { d.delegate = self }
    func download(_ d: WKDownload, decideDestinationUsing r: URLResponse, suggestedFilename name: String, completionHandler: @escaping (URL?) -> Void) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let u = dir.appendingPathComponent(name)
        saved[d] = u
        completionHandler(u)
    }
    func downloadDidFinish(_ d: WKDownload) {
        if let u = saved.removeValue(forKey: d) { Preview.shared.show(u) }
    }
}
