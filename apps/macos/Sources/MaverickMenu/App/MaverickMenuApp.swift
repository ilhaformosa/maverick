import AppKit
import SwiftUI

@main
struct MaverickMenuApp: App {
    @Environment(\.openWindow) private var openWindow
    @NSApplicationDelegateAdaptor(MenuDelegate.self) private var delegate

    var body: some Scene {
        let client = delegate.client
        Window("Maverick", id: "dashboard") {
            Dashboard(client: client)
                .onAppear {
                    #if DEBUG
                        if let mode = ProcessInfo.processInfo.environment["MAVERICK_TEST_APPEARANCE"] {
                            NSApp.appearance = NSAppearance(named: mode == "light" ? .aqua : .darkAqua)
                        }
                    #endif
                    delegate.dashboard = openWindow
                    NSApp.activate(ignoringOtherApps: true)
                }
        }
        .windowResizability(.contentMinSize)
        .defaultSize(width: 840, height: 610)
        .commands {
            CommandGroup(replacing: .appInfo) { AboutMenuButton() }
            CommandGroup(replacing: .newItem) {}
            CommandMenu("Proxy") {
                StatusMenu(client: client, inCommands: true)
                Divider()
                Button("Refresh Status") { client.refresh() }
                    .keyboardShortcut("r", modifiers: .command)
                    .disabled(client.phase != .running)
                Button("Run Local Check") {
                    openWindow(id: "dashboard")
                    NSApp.activate(ignoringOtherApps: true)
                    client.practice()
                }
                .keyboardShortcut("k", modifiers: .command)
                .disabled(!client.canOpenProfileSheet)
                Button("Export Summary…") { client.saveReport() }
                    .keyboardShortcut("e", modifiers: [.command, .shift])
                    .disabled(!client.canExportSummary)
            }
        }
        Window("About Maverick", id: "about") {
            AboutMaverick()
        }
        .windowResizability(.contentMinSize)
        .defaultSize(width: 550, height: 470)
        MenuBarExtra {
            StatusMenu(client: client)
        } label: {
            Label("Maverick · \(client.statusTitle)", systemImage: client.menuIcon)
        }
        .menuBarExtraStyle(.menu)
    }
}

@MainActor
final class MenuDelegate: NSObject, NSApplicationDelegate {
    let client: ClientModel
    private var terminating = false
    var dashboard: OpenWindowAction?

    override init() {
        var root = URL.applicationSupportDirectory.appending(path: "Maverick Menu", directoryHint: .isDirectory)
        #if DEBUG
            root = URL.applicationSupportDirectory.appending(
                path: "Maverick Development", directoryHint: .isDirectory)
            if let dir = ProcessInfo.processInfo.environment["MAVERICK_TEST_HOME"] {
                root = URL(fileURLWithPath: dir, isDirectory: true)
            }
        #endif
        client = ClientModel(library: ProfileLibrary(root: root, core: .bundled()))
        super.init()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        guard let dashboard, !terminating else { return true }
        dashboard(id: "dashboard")
        sender.activate(ignoringOtherApps: true)
        return false
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !client.canQuitNow else { return .terminateNow }
        if !terminating {
            terminating = true
            Task {
                await client.shutdown()
                sender.reply(toApplicationShouldTerminate: true)
            }
        }
        return .terminateLater
    }
}
