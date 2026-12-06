import AppKit
import Foundation

private func isInsideAppBundle() -> Bool {
    Bundle.main.bundleURL.pathExtension == "app"
}

private func runCLIForwarder(args: [String]) -> Never {
    let cwd = FileManager.default.currentDirectoryPath
    let req = CLI.parseArgs(args, cwd: cwd)
    let bundleURL = Bundle.main.bundleURL

    if let json = CLI.encodeJSON(req) {
        DistributedNotificationCenter.default().postNotificationName(
            AppDelegate.openNotificationName,
            object: nil,
            userInfo: ["req": json],
            deliverImmediately: true
        )
    }

    let cfg = NSWorkspace.OpenConfiguration()
    cfg.activates = true
    if let b64 = CLI.encodeBase64(req), !req.isEmpty {
        cfg.arguments = ["--mdv-open=" + b64]
    }
    if let userData = ProcessInfo.processInfo.environment["MDV_USER_DATA"], !userData.isEmpty {
        cfg.environment = ["MDV_USER_DATA": userData]
    }

    let done = DispatchSemaphore(value: 0)
    NSWorkspace.shared.openApplication(at: bundleURL, configuration: cfg) { _, err in
        if let err = err {
            fputs("mdview: failed to open app: \(err.localizedDescription)\n", stderr)
        }
        done.signal()
    }

    let deadline = Date().addingTimeInterval(5.0)
    while done.wait(timeout: .now()) == .timedOut && Date() < deadline {
        RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.05))
    }
    exit(0)
}

private func extractInitialRequest(from argv: [String]) -> OpenRequest {
    for a in argv.dropFirst() {
        if a.hasPrefix("--mdv-open="), let req = CLI.decodeBase64(String(a.dropFirst(11))) {
            return req
        }
    }
    return CLI.parseArgs(Array(argv.dropFirst()), cwd: FileManager.default.currentDirectoryPath)
}

let argv = CommandLine.arguments

if argv.count >= 2 && argv[1] == "--cli" && isInsideAppBundle() {
    runCLIForwarder(args: Array(argv.dropFirst(2)))
}

let initialArgs = (argv.count >= 2 && argv[1] == "--cli") ? [argv[0]] + Array(argv.dropFirst(2)) : argv
let initialRequest = extractInitialRequest(from: initialArgs)

// Single-instance check when launched as a GUI app bundle (disabled in smoke mode).
if isInsideAppBundle() && Smoke.outputDir == nil,
   let bundleId = Bundle.main.bundleIdentifier {
    let myPid = ProcessInfo.processInfo.processIdentifier
    let others = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
        .filter { $0.processIdentifier != myPid }
    if let existing = others.first {
        if !initialRequest.isEmpty, let json = CLI.encodeJSON(initialRequest) {
            DistributedNotificationCenter.default().postNotificationName(
                AppDelegate.openNotificationName,
                object: nil,
                userInfo: ["req": json],
                deliverImmediately: true
            )
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        existing.activate(options: .activateIgnoringOtherApps)
        exit(0)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = AppDelegate(initialRequest: initialRequest)
app.delegate = delegate
app.run()
