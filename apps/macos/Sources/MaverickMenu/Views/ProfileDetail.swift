import SwiftUI

struct ProfileDetail: View {
    @Bindable var client: ClientModel
    @State private var restoring: Profile?

    var body: some View {
        if client.usingOnce {
            Label("One-time session", systemImage: "clock")
            Text("Stopping clears this session’s profile and activity. Your original files and any exported summaries remain.")
            if let preview = client.preview { ProfileSummary(preview: preview) }
        } else if let item = client.catalog.selected {
            if let role = client.revisionStatus { Text(role).font(.headline) }
            VStack(alignment: .leading) { profileActions(item) }
            if item.localPorts != nil {
                Label("Local ports override this revision’s file.", systemImage: "slider.horizontal.3")
                Button("Use Original Ports") { client.resetPorts() }.disabled(!client.canManage)
            }
            Text("This copy contains plaintext credentials. Stopping keeps the copy and any saved reply times.")
                .font(.callout).foregroundStyle(.secondary)
            if let preview = client.preview {
                ProfileSummary(preview: preview)
            } else if !client.libraryNeedsReload && client.profileReviewGuidance == nil {
                Text("Opening the library leaves credentials unread. Choose Recheck Profile to inspect this revision.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            Text("Revision history").font(.headline)
            let revisions = client.catalog.revisions(of: item)
            if let last = revisions.filter({ $0.lastLocalReply != nil }).max(by: {
                ($0.lastLocalReply ?? .distantPast) < ($1.lastLocalReply ?? .distantPast)
            }) {
                DetailRow("Last local reply in this profile", value: last.name)
            }
            Text("A bookmark keeps a reminder. It creates no backup and does not extend access.")
                .font(.callout).foregroundStyle(.secondary)
            ForEach(revisions) { other in
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("\(other.number) · \(other.name)").fontWeight(.medium)
                        if other.isTrial { Text("Trial update").foregroundStyle(.secondary) }
                        if other.preferred == true { Text("Preferred").foregroundStyle(.secondary) }
                        Text("Added \(other.imported.formatted()) · \(other.replyDescription)")
                            .font(.caption).foregroundStyle(.secondary)
                    }.fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if other.isArchived {
                        Text("Archived").foregroundStyle(.secondary)
                    } else if other.id == item.id {
                        Text("Selected").foregroundStyle(.secondary)
                    } else {
                        Button(other.isTrial ? "Try…" : "Restore…") { restoring = other }.disabled(!client.canManage)
                    }
                }
            }
            Text(
                "A past reply cannot prove a credential is still authorized. Never restore a revoked or exposed key."
            )
            .font(.callout).foregroundStyle(.secondary)
            .confirmationDialog(
                "Use this revision?",
                isPresented: Binding(get: { restoring != nil }, set: { if !$0 { restoring = nil } }),
                titleVisibility: .visible, presenting: restoring
            ) { previous in
                Button("Recheck and Select") { client.select(previous, confirmed: true) }
                Button("Cancel", role: .cancel) {}
            } message: { previous in
                Text(previous.selectionWarning)
            }
        } else {
            Text("Choose a profile to review its settings and revision history.")
        }
        Button("Manage Profiles…") { client.showLibrary = true }.disabled(!client.canOpenProfileSheet)
    }

    @ViewBuilder private func profileActions(_ item: Profile) -> some View {
        Button("Import Update…") { client.beginImport(updating: item) }
            .disabled(!client.canManage || client.needsStartReview)
        Button("Change Ports…") { client.beginImport(updating: item, ports: true) }
            .disabled(!client.canChangePorts)
        Button("Recheck Profile") { client.reviewCurrent() }.disabled(!client.canManage)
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
        Text("Only local ports change. Check the addresses in your app after starting.")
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
