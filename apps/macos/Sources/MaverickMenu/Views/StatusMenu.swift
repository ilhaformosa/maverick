import SwiftUI

struct StatusMenu: View {
    let client: ClientModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Text("Maverick · \(client.phase.rawValue)")
        if let name = client.catalog.selected?.name {
            Text(name.count > 30 ? String(name.prefix(27)) + "…" : name)
        }
        Divider()
        if client.canStop {
            Button("Stop Proxy", action: client.stop)
        } else {
            Button("Start Proxy", action: client.start).disabled(!client.canStart)
        }
        if let listeners = client.listeners {
            Button("Copy SOCKS Address", action: client.copySOCKS)
            if let http = listeners.http {
                Button("Copy HTTP Address") { client.copyAddress(http) }
            }
        }
        Button("Show Maverick") {
            NSApp.activate(ignoringOtherApps: true)
            openWindow(id: "dashboard")
        }
        Divider()
        Button("Quit Maverick") { NSApp.terminate(nil) }
            .keyboardShortcut("q")
    }
}

extension ClientModel {
    var menuIcon: String {
        switch phase {
        case .stopped: issue == nil ? "arrow.left.arrow.right.circle" : "exclamationmark.circle"
        case .running: "arrow.left.arrow.right.circle.fill"
        case .starting, .stopping: "ellipsis.circle"
        }
    }
}
