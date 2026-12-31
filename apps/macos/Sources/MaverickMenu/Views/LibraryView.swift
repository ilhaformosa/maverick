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
                "Moving a profile keeps its revisions together. Archiving hides a revision without deleting its file or revoking access."
            )
            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if client.libraryNeedsReload {
                        if !client.showingReloadIssue {
                            Text("Choose Check Again to reload the profile list before making changes.")
                                .foregroundStyle(.orange)
                        }
                    } else if client.libraryAccessFailed {
                        Text("Check access to the folder and its index, then choose Check Again.")
                            .foregroundStyle(.orange)
                    } else if !client.libraryReady {
                        repair
                    }
                    if client.libraryReady && !client.libraryNeedsReload {
                        if !client.recovery.isEmpty { recovery }
                        if let last = client.catalog.lastSuccessful {
                            Label("Last reply · \(last.name)", systemImage: "clock.arrow.circlepath")
                                .font(.headline).lineLimit(1).truncationMode(.middle).help(last.name)
                        }
                        if let previous = client.catalog.previous {
                            Text("Previously selected · \(previous.name)")
                                .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(previous.name)
                        }
                        entries("Available revisions", client.catalog.orderedRevisions)
                        entries("Archived", client.catalog.profiles.filter(\.isArchived))
                        if client.catalog.profiles.isEmpty && client.recovery.isEmpty && !client.libraryAccessFailed {
                            Text("No local copies found. Import the original handoff to start again.")
                        }
                    }
                }.padding(2)
            }
            if client.message != nil { MessageBar(client: client) }
            HStack {
                Button("Check Again") { client.discover() }
                    .disabled(!client.canImport || client.importing || client.candidate != nil)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction).disabled(client.busy)
            }
        }.padding(24).frame(minWidth: 430, idealWidth: 575, minHeight: 410, idealHeight: 555)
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
            } message: { useBackup in
                Text(useBackup
                    ? "Restore an earlier list, including its preferences and reply history. Previously archived copies can reappear. Missing profiles and certificates need a full backup. Nothing will be selected or started."
                    : "Keep the profile folders, any damaged index and a separate copy of any previous index backup. Nothing will be selected or started.")
            }
            .confirmationDialog(
                "Use this revision?",
                isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } }),
                titleVisibility: .visible, presenting: selection
            ) { item in
                Button("Recheck and Select") {
                    client.select(item, confirmed: true)
                }
                Button("Cancel", role: .cancel) {}
            } message: { item in
                Text(item.selectionWarning)
            }
    }

    private var repair: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 12) {
                let missing = client.libraryWarning == .missingIndex
                let hasBackup = client.library.hasBackup
                Label(missing ? "The profile index is missing" : "The profile index is damaged",
                    systemImage: "exclamationmark.triangle")
                    .font(.headline).foregroundStyle(.orange)
                Text("Found \(client.recovery.count) possible copies. Back up the entire private folder before repairing. The index alone cannot restore credentials or certificates.")
                    .fixedSize(horizontal: false, vertical: true)
                Text(
                    hasBackup
                        ? "Restore the last index or start an empty list, then review any unlisted folders."
                        : "No readable index backup found. Check again or start an empty list and review the unlisted folders."
                )
                HStack {
                    if hasBackup {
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
                "Review and registration check the files offline. Register only copies you recognize and can still use. Neither step checks live access. Keep interrupted copies private."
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
                            Text("The client file is missing or inaccessible. Keep this folder private and restore the complete copy or import the original handoff.")
                        }
                        if client.recoveryItem == item, let preview = client.recoveryPreview {
                            ProfileSummary(preview: preview)
                            TextField("Recovered profile name", text: $recoveryName)
                            HStack {
                                Button("Cancel") { client.cancelRecovery() }.disabled(client.busy)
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
                            Text(item.name).fontWeight(.semibold).lineLimit(2).truncationMode(.middle)
                                .help(item.name)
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
                                    Button("Move Profile Up") { client.move(item, by: -1) }
                                        .disabled(profiles.first?.group == item.group)
                                    Button("Move Profile Down") { client.move(item, by: 1) }
                                        .disabled(profiles.last?.group == item.group)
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
        if client.libraryNeedsReload {
            // MessageBar includes the same action while the original error is visible.
            if !client.showingReloadIssue {
                VStack(alignment: .leading, spacing: 8) {
                    Label(
                        client.phase == .stopped
                            ? "Reload the profile list and check the selection."
                            : "Stop the proxy to reload the profile list.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                    ReloadProfiles(client: client)
                }
                .padding(12)
                .background(.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 10))
            }
        } else if client.libraryWarning != nil || client.startSaveFailed || client.replySaveFailed || !client.recovery.isEmpty {
            HStack(alignment: .firstTextBaseline) {
                Label(message, systemImage: "exclamationmark.triangle")
                    .font(.callout).frame(minWidth: 195, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button("Review Library…") { client.showLibrary = true }
                    .disabled(!client.canOpenProfileSheet)
            }.padding(12)
                .background(.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 10))
        }
    }
    private var message: String {
        if client.libraryAccessFailed { return "Check access to your private folder and its index." }
        if client.libraryWarning == .missingIndex { return "The profile index is missing. Check again before repair." }
        if !client.libraryReady { return "The profile index is damaged. You can still use a new handoff once." }
        if client.replySaveFailed {
            return "The selected revision received a reply, but its history could not be saved. Traffic is unaffected. Check disk space and folder access."
        }
        if client.startSaveFailed {
            return "Recent history could not be saved. Check disk space and folder access."
        }
        return "Some copies are missing from the list. Review them while stopped."
    }
}

struct ReloadProfiles: View {
    let client: ClientModel

    var body: some View {
        if client.phase == .stopped && !client.showLibrary && !client.importing {
            Button("Reload Profiles") { client.discover() }
                .disabled(!client.canOpenProfileSheet || client.candidate != nil)
                .help("Read the saved profile list without starting the proxy")
        }
    }
}
