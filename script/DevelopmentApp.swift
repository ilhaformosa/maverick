import AppKit

let path = URL(fileURLWithPath: CommandLine.arguments[2]).standardizedFileURL
let verify = CommandLine.arguments[1] == "verify"
for attempt in 0...50 {
    let running = NSRunningApplication.runningApplications(
        withBundleIdentifier: "io.github.ilhaformosa.Maverick.development"
    ).filter { $0.bundleURL?.standardizedFileURL == path && !$0.isTerminated }
    if verify && !running.isEmpty {
        print("Development app launched")
        exit(0)
    }
    if !verify && running.isEmpty { exit(0) }
    if attempt == 0 && !verify { for app in running { _ = app.terminate() } }
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
}
print(verify ? "Development app did not launch" : "Quit the development app before rebuilding")
exit(1)
