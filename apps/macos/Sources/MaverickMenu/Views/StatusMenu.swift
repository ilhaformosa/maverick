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
            if let message = client.portNotice { Text(message) }
            Text("SOCKS5 · \(listeners.socks)")
            if let report = client.report, let sample = client.sample {
                Text(event("TCP", report.activity.tcpFirstReply, sample))
                Text(event("UDP", report.activity.udpFirstReply, sample))
                if let problem = HistoryItem.recent(report).first(where: \.warning) {
                    Text(String(problem.title.prefix(29)))
                    Text("Failed · \(time(problem.event, sample))")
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

    private func time(_ event: Event, _ sample: Date) -> String {
        event.date(at: sample).formatted(.dateTime.month(.twoDigits).day().hour().minute().second())
    }

    private func event(_ label: String, _ item: Event?, _ sample: Date) -> String {
        guard let item else { return "\(label) · No reply recorded" }
        return "\(label) reply · \(time(item, sample))"
    }
}

extension ClientModel {
    var menuProfileName: String? {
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
