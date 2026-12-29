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
        if client.onceSwitchDue { Text("Scheduled switch time passed · Check Maverick") }
        if client.libraryNeedsReload {
            Text(client.phase == .stopped ? "Reload profiles in Maverick" : "Stop to reload profiles")
        } else if !client.libraryReady {
            Text("Check profile library")
        } else if client.profileReviewGuidance != nil {
            Text("Review the profile in Maverick")
        }
        if let listeners = client.availableListeners {
            if client.replySaveFailed || client.startSaveFailed { Text("Check unsaved history in Maverick") }
            if client.temporary { Text("Temporary ports in use") }
            if client.changedPorts { Text("Check the app’s local addresses") }
            Text("SOCKS5 · \(listeners.socks)")
            Text("HTTP CONNECT · \(listeners.http ?? "Off for this profile")")
            ForEach(client.menuLines, id: \.self) { line in Text(line) }
        } else if let issue = client.issue, !client.showingReloadIssue {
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

    var showingReloadIssue: Bool {
        libraryNeedsReload && (issue == .libraryChanged || issue == .missingIndex)
    }

    var profileReviewGuidance: String? {
        guard !usingOnce, catalog.selected != nil else { return nil }
        if needsStartReview && phase == .stopped {
            return "Choose Recheck Profile. Verify the address, credentials and trust settings before starting."
        }
        if savedMaterialChanged {
            if phase != .stopped {
                return "Profile shows this run’s settings. The saved files may differ. Stop the proxy, then choose Recheck Profile."
            }
            if preview == nil {
                return "The saved files changed or couldn’t be read. Recheck the profile before starting again."
            }
            return "The saved files were checked offline. Start the proxy and confirm a new reply in your app."
        }
        if credentialChanged {
            return phase == .stopped
                ? "The last reply cannot verify the scheduled credential. Start the proxy and check a new reply in your app."
                : "An open connection may use the earlier credential. To verify access, restart the proxy and check a new reply in your app."
        }
        return nil
    }

    // Keep the role and revision outside any truncated name.
    var revisionStatus: String? {
        guard let item = catalog.selected else { return nil }
        if usingOnce {
            let role = libraryNeedsReload ? "Last selection" : "Next start"
            return "\(role) · \(item.revisionLabel) · \(item.shortName)"
        }
        let role = switch phase {
        case .stopped: libraryNeedsReload ? "Last selection" : "Next start"
        case .starting: "Starting"
        case .running where statusOverdue: "Selected"
        case .running where libraryNeedsReload || savedMaterialChanged || credentialChanged: "This run"
        case .running: "Now and on restart"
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
        case .stopped: issue == nil && libraryReady && !libraryNeedsReload ? "arrow.left.arrow.right.circle" : "exclamationmark.circle"
        case .running: statusOverdue ? "exclamationmark.circle" : "arrow.left.arrow.right.circle.fill"
        case .starting, .stopping: "ellipsis.circle"
        }
    }
}
