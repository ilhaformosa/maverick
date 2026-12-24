import SwiftUI

struct LibraryView: View {
    @Bindable var client: ClientModel
    @Environment(\.dismiss) private var dismiss
    @State private var renameID: UUID?
    @State private var renameText = ""
    @State private var recoveryName = ""
    @State private var restore: Bool?
    @State private var selection: Profile?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label("Profile Library", systemImage: "folder").font(.title2.bold())
                Spacer()
                if client.busy { ProgressView().controlSize(.small) }
                Button("Show in Finder") { NSWorkspace.shared.open(client.library.root) }
            }
            Text(
                "Archiving hides a revision from the sidebar. Copies and credentials stay on this Mac. Only your operator can revoke access."
            )
            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if !client.libraryReady {
                        repair
                    } else {
                        if !client.recovery.isEmpty { recovery }
                        if let last = client.catalog.lastSuccessful {
                            Label("Last reply · \(last.name)", systemImage: "clock.arrow.circlepath")
                                .font(.headline).fixedSize(horizontal: false, vertical: true)
                        }
                        if let previous = client.catalog.previous {
                            Text("Previously selected · \(previous.name)")
                                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                        }
                        entries("Available revisions", client.catalog.active)
                        entries("Archived", client.catalog.profiles.filter(\.isArchived))
                        if client.catalog.profiles.isEmpty && client.recovery.isEmpty {
                            Text("No local copies found. Import the original handoff to start again.")
                        }
                    }
                }.padding(2)
            }
            if client.issue != nil { MessageBar(client: client) }
            HStack {
                Button("Check Again") { client.discover() }.disabled(client.busy)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction).disabled(client.busy)
            }
        }.padding(24).frame(width: 590, height: 560)
            .interactiveDismissDisabled(client.busy)
            .onAppear { client.discover() }
            .onDisappear { client.cancelRecovery() }
            .confirmationDialog(
                "Repair the library index?",
                isPresented: Binding(get: { restore != nil }, set: { if !$0 { restore = nil } }),
                titleVisibility: .visible, presenting: restore
            ) { useBackup in
                Button(useBackup ? "Restore Index" : "Create Empty Index") {
                    client.repair(fromBackup: useBackup)
                }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("The damaged index and private folders are kept. No profile will be selected or started.")
            }
            .confirmationDialog(
                "Use this revision?",
                isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } }),
                titleVisibility: .visible, presenting: selection
            ) { item in
                Button("Check and Select") {
                    client.select(item, confirmed: true)
                    dismiss()
                }
                Button("Cancel", role: .cancel) {}
            } message: { item in
                Text(item.selectionWarning)
            }
    }

    private var repair: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 12) {
                Label("The profile index needs attention", systemImage: "exclamationmark.triangle")
                    .font(.headline).foregroundStyle(.orange)
                Text(
                    "Found \(client.recovery.count) possible copies. Restore the last index or start an empty list, then review any unlisted folders. Keep a private backup before repairing."
                )
                HStack {
                    if client.library.hasBackup {
                        Button("Use Index Backup…") { restore = true }.buttonStyle(.borderedProminent)
                    }
                    Button("Start Empty List…") { restore = false }
                }
            }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var recovery: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Review unlisted copies").font(.headline)
            Text(
                "Review checks a saved file offline. Register only copies you recognize and still have permission to use. An interrupted save or older import may contain credentials."
            )
            .foregroundStyle(.secondary)
            ForEach(client.recovery) { item in
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            VStack(alignment: .leading) {
                                Text(item.label).fontWeight(.medium)
                                Text(
                                    "\(item.id.uuidString.prefix(8)) · \(item.date?.formatted() ?? "Date unknown")"
                                )
                                .font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button("Review") {
                                recoveryName = client.catalog.suggestedName
                                client.inspect(item)
                            }
                            .disabled(!client.canManage || !item.reviewable)
                        }
                        if !item.reviewable {
                            Text("No checked client file. Keep this folder private and import the originals again.")
                        }
                        if client.recoveryItem == item, let preview = client.recoveryPreview {
                            ProfileSummary(preview: preview)
                            TextField("Recovered profile name", text: $recoveryName)
                            HStack {
                                Button("Cancel") { client.cancelRecovery() }
                                Spacer()
                                Button("Register Copy") { client.register(name: recoveryName) }
                                    .disabled(!client.canManage)
                            }
                        }
                    }.padding(8)
                }
            }
        }
    }

    @ViewBuilder private func entries(_ title: String, _ profiles: [Profile]) -> some View {
        if !profiles.isEmpty {
            Text(title).font(.headline)
            ForEach(profiles) { item in
                GroupBox {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            if item.isRetained {
                                Image(systemName: "bookmark.fill").accessibilityLabel("Bookmarked")
                            }
                            Text(item.name).fontWeight(.semibold).lineLimit(2)
                            Spacer()
                            if item.isArchived {
                                Button("Unarchive") { client.archive(item, archived: false) }
                            } else if item.id == client.catalog.selectedID {
                                Label("Selected", systemImage: "checkmark")
                            } else {
                                Button("Select…") { selection = item }
                            }
                            Menu {
                                Button("Rename…") {
                                    renameID = item.id
                                    renameText = item.name
                                }
                                Button(item.isRetained ? "Remove Bookmark" : "Bookmark") {
                                    client.retain(item)
                                }
                                if !item.isArchived {
                                    Button("Move Up") { client.move(item, by: -1) }.disabled(
                                        profiles.first?.id == item.id)
                                    Button("Move Down") { client.move(item, by: 1) }.disabled(
                                        profiles.last?.id == item.id)
                                    Divider()
                                    Button("Archive") { client.archive(item, archived: true) }
                                }
                            } label: {
                                Label("Manage \(item.name)", systemImage: "ellipsis.circle").labelStyle(
                                    .iconOnly)
                            }.fixedSize()
                        }
                        if renameID == item.id {
                            HStack {
                                TextField("Profile name", text: $renameText)
                                Button("Save Name") {
                                    client.rename(item, to: renameText)
                                    if client.catalog.profiles.first(where: { $0.id == item.id })?.name
                                        == renameText.trimmingCharacters(in: .whitespacesAndNewlines)
                                    { renameID = nil }
                                }
                                Button("Cancel") { renameID = nil }
                            }
                        }
                        if item.isTrial { Text("Trial update") }
                        if item.preferred == true { Text("Preferred revision") }
                        if item.recovered == true { Text("Recovered separately. Earlier revision links are unknown.") }
                        Text("Revision \(item.number) · Added \(item.imported.formatted())")
                        Text("Last start · \(item.lastStarted?.formatted() ?? "No record")")
                        Text(item.replyDescription)
                        if let tcp = item.lastTCPReply {
                            DetailRow("TCP reply", value: tcp.formatted())
                        }
                        if let udp = item.lastUDPDelivery {
                            DetailRow("UDP sent locally", value: udp.formatted())
                        }
                    }.font(.callout).padding(8)
                }.disabled(!client.canManage)
            }
        }
    }
}

struct LibraryNotice: View {
    @Bindable var client: ClientModel
    var body: some View {
        if client.libraryWarning != nil || client.startSaveFailed || client.replySaveFailed || !client.recovery.isEmpty {
            HStack(alignment: .firstTextBaseline) {
                Label(message, systemImage: "exclamationmark.triangle")
                    .font(.callout).frame(minWidth: 195, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button("Review Library…") { client.showLibrary = true }
                    .disabled(client.busy || client.phase != .stopped)
            }.padding(12)
                .background(.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 10))
        }
    }
    private var message: String {
        if !client.libraryReady { return "The profile index is missing or unreadable. Imports are paused." }
        if client.replySaveFailed {
            return "The selected revision received a reply, but its history could not be saved. Traffic is unaffected. Check disk space and folder access."
        }
        if client.startSaveFailed {
            return "Recent history could not be saved. Check disk space and folder access."
        }
        if client.libraryWarning != nil { return "Check access to your private folder." }
        return "Some copies are missing from the list. Review them while stopped."
    }
}
