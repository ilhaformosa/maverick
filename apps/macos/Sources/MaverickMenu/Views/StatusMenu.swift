import SwiftUI

struct StatusMenu: View {
    @Bindable var client: ClientModel
    var inCommands = false
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Text("Maverick · \(client.statusTitle)")
        if let name = client.menuProfileName { Text(name) }
        if let role = client.revisionStatus { Text(role) }
        if let other = client.savedAlternative { Text(other) }
        if !client.libraryReady { Text("Check profile library") }
        if let listeners = client.availableListeners {
            if client.replySaveFailed || client.startSaveFailed { Text("Check unsaved history in Maverick") }
            if client.temporary { Text("Temporary ports in use") }
            if client.changedPorts { Text("Check the app’s local addresses") }
            Text("SOCKS5 · \(listeners.socks)")
            Text("HTTP CONNECT · \(listeners.http ?? "Off for this profile")")
            ForEach(client.menuLines, id: \.self) { line in Text(line) }
        } else if let issue = client.issue {
            Text(issue == .addressInUse ? "Local port in use" : "Check details in Maverick")
        }
        Divider()
        Button(client.canStop ? "Stop Proxy" : "Start Proxy", action: client.toggleProxy)
            .keyboardShortcut(inCommands && !client.importing ? KeyboardShortcut(.return, modifiers: .command) : nil)
            .disabled(!client.canStop && !client.canStart)
        if let listeners = client.availableListeners {
            Button("Use in an App…") {
                guard client.availableListeners != nil else { return }
                show()
                client.guide = true
            }
            .keyboardShortcut(inCommands ? KeyboardShortcut("u", modifiers: .command) : nil)
            Button("Copy SOCKS Address", action: client.copySOCKS)
                .keyboardShortcut(inCommands ? KeyboardShortcut("c", modifiers: [.shift, .command]) : nil)
            if let http = listeners.http {
                Button("Copy HTTP Address") { client.copyAddress(http) }
                    .keyboardShortcut(inCommands ? KeyboardShortcut("c", modifiers: [.option, .command]) : nil)
            }
        }
        if client.canRetryWithFreePorts {
            Button("Use Free Ports Once") { client.retryWithFreePorts() }
        }
        if !inCommands && client.statusOverdue {
            Button("Refresh Status") { client.refresh() }
        }
        if client.hasReport {
            Button(client.trafficCheck.phase.running ? "End Check and View Activity" : "View Activity") {
                guard client.canShowActivity else { return }
                show()
                client.guide = false
                client.showActivity = true
            }
            .disabled(!client.canShowActivity)
        }
        if inCommands {
            Divider()
            Button("Import Profile…") {
                show()
                client.beginImport()
            }
            .keyboardShortcut("i", modifiers: .command)
            .disabled(!client.canOpenProfileSheet)
            Button("Manage Profiles…") {
                show()
                client.showLibrary = true
            }
            .keyboardShortcut("l", modifiers: .command)
            .disabled(!client.canOpenProfileSheet)
        }
        Button("Show Maverick", action: show)
        if !inCommands {
            Divider()
            AboutMenuButton()
            Button("Quit Maverick") { NSApp.terminate(nil) }.keyboardShortcut("q")
        }
    }

    private func show() {
        openWindow(id: "dashboard")
        NSApp.activate(ignoringOtherApps: true)
    }
}

extension ClientModel {
    var menuProfileName: String? { usingOnce ? "One-Time Session" : catalog.selected?.shortName }

    // Keep the role and revision outside any truncated name.
    var revisionStatus: String? {
        guard let item = catalog.selected else { return nil }
        if usingOnce { return "Next start · \(item.revisionLabel) · \(item.shortName)" }
        let role = switch phase {
        case .stopped: "Next start"
        case .starting: "Starting"
        case .running: statusOverdue ? "Selected" : "Now and on restart"
        case .stopping: "Stopping"
        }
        return "\(role) · \(item.revisionLabel)"
    }

    var savedAlternative: String? {
        guard !usingOnce, let selected = catalog.selected, selected.preferred != true,
            let other = catalog.alternative(to: selected)
        else { return nil }
        let role = other.preferred == true ? "Preferred" : "Also saved"
        return "\(role) · Revision \(other.number) · \(other.shortName)"
    }

    var menuIcon: String {
        switch phase {
        case .stopped: issue == nil && libraryReady ? "arrow.left.arrow.right.circle" : "exclamationmark.circle"
        case .running: statusOverdue ? "exclamationmark.circle" : "arrow.left.arrow.right.circle.fill"
        case .starting, .stopping: "ellipsis.circle"
        }
    }
}
