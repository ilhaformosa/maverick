import AppKit
import SwiftUI

@main
struct MaverickMenuApp: App {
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
                    NSApp.activate(ignoringOtherApps: true)
                }
        }
        .windowResizability(.contentMinSize)
        .defaultSize(width: 840, height: 610)
        .commands {
            CommandGroup(replacing: .newItem) {}
            CommandMenu("Proxy") {
                Button(client.canStop ? "Stop Proxy" : "Start Proxy") {
                    if client.canStop { client.stop() } else { client.start() }
                }
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(!client.canStop && !client.canStart)
                Button("Copy SOCKS Address") { client.copySOCKS() }
                    .keyboardShortcut("c", modifiers: [.command, .shift])
                    .disabled(client.listeners == nil)
                Divider()
                Button("Run Local Check") { client.practice() }
                    .keyboardShortcut("k", modifiers: .command)
                    .disabled(!client.canManage || client.importing)
                Button("Export Summary…") { client.saveReport() }
                    .keyboardShortcut("e", modifiers: [.command, .shift])
                    .disabled(client.report == nil || client.importing)
            }
        }
        MenuBarExtra {
            StatusMenu(client: client)
        } label: {
            Label("Maverick · \(client.phase.rawValue)", systemImage: client.menuIcon)
        }
        .menuBarExtraStyle(.menu)
    }
}

@MainActor
final class MenuDelegate: NSObject, NSApplicationDelegate {
    let client: ClientModel
    private var terminating = false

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
