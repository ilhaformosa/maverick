import SwiftUI

struct ProfileDetail: View {
    @Bindable var client: ClientModel
    @State private var restoring: Profile?

    var body: some View {
        if let item = client.catalog.selected {
            HStack {
                Button("Import Update…") { client.beginImport(updating: item) }
                    .disabled(!client.canManage)
                Button("Change Ports…") { client.beginImport(updating: item, ports: true) }
                    .disabled(!client.canManage || client.preview == nil)
                Spacer()
                Button("Recheck") { client.reviewCurrent() }.disabled(!client.canManage)
            }
            if let preview = client.preview {
                ProfileSummary(preview: preview)
                let ports = Ports(preview.identity.listeners)
                GroupBox {
                    VStack(spacing: 8) {
                        DetailRow("SOCKS5 port", value: port(ports.socks))
                        if let http = ports.http { DetailRow("HTTP CONNECT port", value: port(http)) }
                        if let dns = ports.dns { DetailRow("DNS port", value: port(dns)) }
                        Text(
                            "Saved settings. Updates create an independent private copy. Keep the old files until a new request succeeds."
                        )
                        .font(.callout).foregroundStyle(.secondary)
                    }.padding(10)
                }
            }
            Text("Revision history").font(.headline)
            ForEach(client.catalog.revisions(of: item)) { other in
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("\(other.number) · \(other.name)").fontWeight(.medium)
                        Text("Added \(other.imported.formatted()) · \(reply(other))")
                            .font(.caption).foregroundStyle(.secondary)
                    }.fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if other.isArchived {
                        Text("Archived").foregroundStyle(.secondary)
                    } else if other.id == item.id {
                        Text("Selected").foregroundStyle(.secondary)
                    } else {
                        Button("Restore…") { restoring = other }.disabled(!client.canManage)
                    }
                }
            }
            Text(
                "A past reply cannot prove a credential is still authorized. Never restore a revoked or exposed key."
            )
            .font(.callout).foregroundStyle(.secondary)
            .confirmationDialog(
                "Restore this revision?",
                isPresented: Binding(get: { restoring != nil }, set: { if !$0 { restoring = nil } }),
                titleVisibility: .visible, presenting: restoring
            ) { previous in
                Button("Recheck and Select") { client.select(previous) }
                Button("Cancel", role: .cancel) {}
            } message: { previous in
                Text("Confirm “\(previous.name)” is still authorized. This leaves the proxy stopped.")
            }
        } else {
            Text("Choose a profile to review its settings and revision history.")
        }
        Button("Manage Profiles…") { client.showLibrary = true }.disabled(!client.canManage)
    }

    private func port(_ value: UInt16) -> String { value == 0 ? "Automatic" : String(value) }
    private func reply(_ item: Profile) -> String {
        item.lastReply.map { "Last reply \($0.formatted())" } ?? "No reply recorded"
    }
}

struct PortFields: View {
    @Binding var socks: String
    @Binding var http: String
    @Binding var dns: String
    let current: Listeners

    var body: some View {
        Text("Choose local ports").font(.headline)
        Text(
            "Enter 1–65535 for a fixed port. Use 0 to let macOS assign a port on each start. Maverick checks availability when you start."
        )
        Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 12) {
            port("SOCKS5", $socks)
            if current.http != nil { port("HTTP CONNECT", $http) }
            if current.dns != nil { port("DNS relay", $dns) }
        }
        Text("Only Maverick’s listener ports change. Update your app after switching revisions.")
            .foregroundStyle(.secondary)
    }

    private func port(_ label: String, _ value: Binding<String>) -> some View {
        GridRow {
            Text(label)
            TextField(label, text: value).labelsHidden().textFieldStyle(.roundedBorder)
                .accessibilityLabel("\(label) port").frame(width: 108)
        }
    }
}
