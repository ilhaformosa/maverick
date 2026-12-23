import SwiftUI

struct StatusMenu: View {
    @Bindable var client: ClientModel
    var inCommands = false
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Text("Maverick · \(client.phase.rawValue)")
        if let name = client.menuProfileName { Text(name) }
        if !client.libraryReady { Text("Check profile library") }
        if let listeners = client.listeners {
            if client.temporary { Text("Temporary ports in use") }
            if client.changedPorts { Text("Update the app’s ports") }
            Text("SOCKS5 · \(listeners.socks)")
            if let summary = client.summary(at: .now) {
                if summary.stale {
                    Text("Status unavailable")
                } else {
                    Text(String(("TCP · " + summary.tcp.text).prefix(30)))
                    Text(String(("UDP · " + summary.udp.text).prefix(30)))
                    if let label = summary.failureLabel, let failure = summary.recentFailure {
                        Text("\(label) · \(summary.age(failure))")
                    }
                }
            }
        } else if let issue = client.issue {
            Text(issue == .addressInUse ? "Local port in use" : "Check details in Maverick")
        }
        Divider()
        Button(client.canStop ? "Stop Proxy" : "Start Proxy", action: client.toggleProxy)
            .keyboardShortcut(inCommands ? KeyboardShortcut(.return, modifiers: .command) : nil)
            .disabled(!client.canStop && !client.canStart)
        if let listeners = client.listeners {
            Button("Use in an App…") {
                show()
                client.guide = true
            }
            .keyboardShortcut(inCommands ? KeyboardShortcut("u", modifiers: .command) : nil)
            Button("Copy SOCKS Address", action: client.copySOCKS)
                .keyboardShortcut(inCommands ? KeyboardShortcut("c", modifiers: [.shift, .command]) : nil)
            if let http = listeners.http {
                Button("Copy HTTP Address") { client.copyAddress(http) }
            }
        }
        if client.report != nil {
            Button("View Activity") {
                show()
                client.showActivity = true
            }
        }
        Button("Show Maverick", action: show)
        if !inCommands {
            Divider()
            Button("Quit Maverick") { NSApp.terminate(nil) }.keyboardShortcut("q")
        }
    }

    private func show() {
        openWindow(id: "dashboard")
        NSApp.activate(ignoringOtherApps: true)
    }
}

extension ClientModel {
    var menuProfileName: String? {
        if usingOnce { return "One-Time Session" }
        guard let name = catalog.selected?.name else { return nil }
        // Preserve revision suffixes when space in the menu is limited.
        return name.count > 30 ? String(name.prefix(20)) + "…" + name.suffix(9) : name
    }

    var menuIcon: String {
        switch phase {
        case .stopped: issue == nil && libraryReady ? "arrow.left.arrow.right.circle" : "exclamationmark.circle"
        case .running: "arrow.left.arrow.right.circle.fill"
        case .starting, .stopping: "ellipsis.circle"
        }
    }
}
