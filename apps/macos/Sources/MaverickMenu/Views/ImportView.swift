import SwiftUI
import UniformTypeIdentifiers

struct ImportView: View {
    @Bindable var client: ClientModel
    @Environment(\.dismiss) private var dismiss
    @State private var portable = false
    @State private var yaml: URL?
    @State private var link = PortableSelection()
    @State private var name = ""
    @State private var cancelling = false
    @State private var confirmedID: UUID?
    enum Choice { case once, ports, copy }
    private var canOfferSaving: Bool { client.libraryReady && !client.libraryNeedsReload }
    var initialChoice: Choice { client.portRevision && canOfferSaving ? .ports : .once }

    @State private var choice = Choice.once
    @State private var duplicate: Profile?
    @State private var freePorts = false
    @State private var socksPort = ""
    @State private var httpPort = ""
    @State private var dnsPort = ""
    @FocusState private var editingName: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
            if let previous = client.updating {
                Text("Compare with “\(previous.name)”").foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if client.usingOnce {
                        ProgressView("Starting the proxy…")
                            .frame(maxWidth: .infinity).padding()
                    } else if let candidate = client.candidate {
                        Label("Profile checked offline. No server was contacted.", systemImage: "checkmark.circle")
                            .fixedSize(horizontal: false, vertical: true)
                        if canOfferSaving {
                            Picker("After review", selection: $choice) {
                                Text("Use Once").tag(Choice.once)
                                if candidate.localPorts != nil { Text("Ports Only").tag(Choice.ports) }
                                Text(candidate.localPorts == nil ? "Save on This Mac" : "Full Copy").tag(Choice.copy)
                            }
                            .pickerStyle(.segmented)
                            .disabled(client.busy)
                        } else {
                            Label("Use Once · Your library stays untouched.", systemImage: "clock")
                            if client.libraryNeedsReload {
                                Text("To save changes, cancel and reload the list in Manage Profiles.")
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        if choice == .ports {
                            Text("Save only ports with this revision on this Mac. The credential file stays unchanged. You can restore the original ports in Profile.")
                                .fixedSize(horizontal: false, vertical: true)
                        } else if choice == .copy {
                            Text(
                                candidate.updating == nil
                                    ? "Save and select this profile for the next start. The owner-only copy contains plaintext credentials."
                                    : "Save and select this trial for the next start. Earlier copies stay available. The new owner-only copy contains plaintext credentials."
                            )
                            .fixedSize(horizontal: false, vertical: true)
                            TextField("Profile name", text: $name, prompt: Text("A name you’ll recognize"))
                                .textFieldStyle(.roundedBorder).controlSize(.large)
                                .focused($editingName)
                                .onAppear {
                                    if name.isEmpty {
                                        name =
                                            candidate.updating.map(client.catalog.nextName(for:))
                                            ?? client.catalog.suggestedName
                                    }
                                    editingName = true
                                }
                                .task(id: candidate.id) {
                                    let match = await client.library.duplicate(for: candidate, in: client.catalog)
                                    guard !Task.isCancelled, candidate.id == client.candidate?.id else { return }
                                    duplicate = match
                                }
                            if let duplicate {
                                MatchingProfile(
                                    profile: duplicate, proposed: Ports(candidate.preview.identity.listeners),
                                    selected: duplicate.id == client.catalog.selectedID
                                ) {
                                    client.select(duplicate, confirmed: true, matching: candidate.id)
                                }
                                .disabled(!client.canManage || cancelling)
                            }
                        } else {
                            Text(
                                "Start without saving a profile, credentials or history. Keep your original files to use it again."
                            )
                            .fixedSize(horizontal: false, vertical: true)
                            let ports = Ports(candidate.preview.identity.listeners)
                            if !client.oncePortConflict,
                                [ports.socks, ports.http, ports.dns].contains(where: { ($0 ?? 0) != 0 })
                            {
                                Toggle("Use automatic ports this time", isOn: $freePorts)
                            }
                        }
                        DetailRow("Source", value: candidate.source.label)
                        if let previous = candidate.previous, let changes = candidate.preview.identity.changes {
                            if candidate.updating?.localPorts != nil && !client.portRevision {
                                Label("A new revision uses its own ports. Local overrides stay with the earlier revision.",
                                    systemImage: "slider.horizontal.3")
                            }
                            RevisionReview(previous: previous, proposed: candidate.preview, changes: changes)
                        }
                        Text("Confirm the address, certificate name and trust settings with the operator before continuing.")
                            .fixedSize(horizontal: false, vertical: true)
                        ProfileSummary(preview: candidate.preview)
                    } else if client.portRevision {
                        if client.needsStartReview {
                            Text("Cancel and choose Recheck Profile before changing ports.")
                        } else if let preview = client.preview {
                            PortFields(
                                socks: $socksPort, http: $httpPort, dns: $dnsPort,
                                current: preview.identity.listeners)
                        } else if !client.busy {
                            Button("Recheck Profile") { client.reviewCurrent(announce: false) }
                        }
                    } else {
                        filePicker
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            if let candidate = client.candidate, candidate.updating != nil {
                Toggle(
                    "I verified the changes and trust this revision.",
                    isOn: Binding(
                        get: { confirmedID == candidate.id },
                        set: { confirmedID = $0 ? candidate.id : nil })
                )
                .toggleStyle(.checkbox)
                .fixedSize(horizontal: false, vertical: true)
            }
            MessageBar(client: client)
            Divider()
            HStack {
                Button(cancelling ? "Cancelling…" : "Cancel") {
                    cancelling = true
                    Task {
                        await client.cancelImport()
                        dismiss()
                    }
                }
                .keyboardShortcut(.cancelAction)
                .disabled(cancelling)
                if client.candidate != nil {
                    Button("Back") {
                        confirmedID = nil
                        freePorts = false
                        choice = .once
                        duplicate = nil
                        client.discard()
                        client.issue = nil
                    }.disabled(client.busy)
                }
                Spacer()
                if client.busy {
                    ProgressView().controlSize(.small)
                    Text(client.reviewProgress ?? "Checking…")
                        .font(.callout).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if client.usingOnce {
                    EmptyView()
                } else if let candidate = client.candidate {
                    let trusted = candidate.updating == nil || confirmedID == candidate.id
                    let allowed = client.canImport && trusted && !cancelling
                    if choice == .ports {
                        Button("Save Ports") {
                            if client.savePorts(confirmedID: confirmedID) { dismiss() }
                        }.keyboardShortcut(.defaultAction).disabled(!allowed || !client.canChangePorts)
                    } else if choice == .copy {
                        Button(client.updating == nil ? "Save Profile" : "Save Revision") {
                            if client.save(name: name, confirmedID: confirmedID) { dismiss() }
                        }.keyboardShortcut(.defaultAction)
                            .disabled(!allowed || !client.canManage || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    } else {
                        let retry = client.oncePortConflict
                        Button(retry ? "Retry with Free Ports" : "Start Once") {
                            _ = client.useOnce(confirmedID: confirmedID, freePorts: freePorts || retry)
                        }
                        .keyboardShortcut(.return, modifiers: .command)
                        .buttonStyle(.borderedProminent).disabled(!allowed || cancelling)
                    }
                } else {
                    Button("Review") { review() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canReview || cancelling || client.busy)
                }
            }
        }.padding(22).frame(minWidth: 430, idealWidth: 560, minHeight: 430, idealHeight: 580)
            .onChange(of: canOfferSaving) { _, available in
                if !available { choice = .once }
            }
            .onChange(of: client.phase) { _, state in
                if state == .running && client.usingOnce && !cancelling { dismiss() }
            }
            .onChange(of: client.preview?.identity.listeners, initial: true) { _, listeners in
                if client.portRevision, let current = listeners, !client.usingOnce {
                    let ports = Ports(current)
                    socksPort = String(ports.socks)
                    httpPort = String(ports.http ?? 0)
                    dnsPort = String(ports.dns ?? 0)
                }
            }
            .onChange(of: client.candidate?.id) { _, id in
                guard id != nil, !client.oncePortConflict else { return }
                duplicate = nil
                freePorts = false
                choice = initialChoice
            }
            .task(id: portable ? link.revision : nil) {
                guard portable, link.requirements == nil else { return }
                let revision = link.revision
                if link.file == nil {
                    guard !link.text.isEmpty else { return }
                    do { try await Task.sleep(for: .milliseconds(220)) } catch { return }
                }
                guard !Task.isCancelled, !cancelling, revision == link.revision else { return }
                client.checkLink(file: link.file, text: link.text) { data, needed in
                    link.accept(data, needs: needed, for: revision)
                }
            }
            .onChange(of: link.revision) {
                confirmedID = nil
                client.issue = nil
            }
            .onChange(of: portable) { client.issue = nil }
            .interactiveDismissDisabled(client.busy || client.usingOnce || cancelling)
    }

    private var title: String {
        if client.candidate != nil { return "Review Profile" }
        if client.portRevision { return "Change Local Ports" }
        return client.updating == nil ? "Import Profile" : "Import Update"
    }

    private var canReview: Bool {
        if client.portRevision { return client.preview != nil && !client.needsStartReview }
        if portable { return link.source != nil }
        return yaml != nil
    }

    private var filePicker: some View {
        VStack(alignment: .leading, spacing: 16) {
            Picker("Profile format", selection: $portable) {
                Text("Client File").tag(false)
                Text("Portable Link or QR").tag(true)
            }.pickerStyle(.segmented).labelsHidden()
            if portable {
                choose("Link file or QR", file: $link.file)
                if link.file == nil {
                    SecureField("Or paste a portable v2 link", text: $link.text)
                        .textFieldStyle(.roundedBorder)
                } else if !link.text.isEmpty {
                    Text("Using the selected file. Clear it to check the pasted link again.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                if let title = link.sourceTitle {
                    HStack {
                        if link.requirements != nil {
                            Label("\(title) checked on this Mac", systemImage: "checkmark.circle")
                        } else {
                            Text("Source · \(title)")
                        }
                        Spacer()
                        Button("Check Again") { link.recheck() }
                            .controlSize(.small)
                            .accessibilityLabel("Check \(title.lowercased()) again")
                            .help("Check this source again and clear the matching file selections")
                    }.font(.callout)
                }
                if let requirements = link.requirements {
                    Text("Choose the private credential from the same export. Rechecking clears these selections.")
                    choose("Credential file", file: $link.credential)
                    if requirements.outer { choose("Server CA", file: $link.issuer) }
                    if requirements.origin { choose("Origin CA", file: $link.origin) }
                    Label(
                        requirements.outer || requirements.origin
                            ? "The certificates shown above are required. Use public PEM files."
                            : "No additional CA files are required.", systemImage: "doc.badge.gearshape"
                    )
                    .font(.callout).foregroundStyle(.secondary)
                } else {
                    Text("Choose a link file, a Maverick text QR or a QR image. Matching files come next.")
                }
            } else {
                choose("Private YAML", file: $yaml)
                Text(
                    "Choose the private client file from a trusted operator. Keep any matching public CA files in their original relative locations."
                )
                Text(
                    "Use owner-only access. If this file was shared with other users, ask the operator for a new credential."
                )
            }
            Label(
                "Set up each app separately. Local ports have no app-specific login. System networking stays unchanged.",
                systemImage: "info.circle"
            )
            .foregroundStyle(.secondary)
        }
        .fixedSize(horizontal: false, vertical: true)
        .disabled(client.busy || cancelling)
    }

    private func choose(_ label: String, file: Binding<URL?>) -> some View {
        HStack(spacing: 8) {
            Text(label).fontWeight(.medium)
            Spacer()
            if let current = file.wrappedValue {
                Text(current.lastPathComponent).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                    .help(current.lastPathComponent)
                Button {
                    file.wrappedValue = nil
                    client.issue = nil
                } label: {
                    Label("Clear \(label)", systemImage: "xmark.circle.fill").labelStyle(.iconOnly)
                }.buttonStyle(.plain)
            }
            ImportFileButton(label: label, file: file, client: client)
        }
    }

    private func review() {
        if client.portRevision, let old = client.updating, let current = client.preview?.identity.listeners {
            guard let socks = UInt16(socksPort), let http = UInt16(httpPort), let dns = UInt16(dnsPort)
            else {
                client.issue = .invalidPort
                return
            }
            client.prepare(
                .ports(
                    old,
                    Ports(
                        socks: socks, http: current.http == nil ? nil : http,
                        dns: current.dns == nil ? nil : dns)))
        } else if !portable, let yaml {
            client.prepare(.yaml(yaml))
        } else if portable, let source = link.source {
            client.prepare(source)
        }
    }
}

struct MatchingProfile: View {
    let profile: Profile
    let proposed: Ports
    let selected: Bool
    let choose: () -> Void
    @State private var confirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label("Matching files · \(profile.revisionLabel) · \(profile.name)", systemImage: "doc.on.doc")
                .fontWeight(.medium)
            if let saved = profile.localPorts {
                let changes = saved.changes(from: proposed)
                if changes.isEmpty {
                    Text("The saved port preferences match this handoff.")
                } else {
                    Text("Local ports on this Mac · handoff → saved copy")
                    ForEach(changes, id: \.self) { Text($0).monospacedDigit() }
                }
            } else {
                Text("The saved copy has no local port overrides.")
            }
            if selected {
                Text("Already selected. Cancel to keep it without saving another copy.")
            } else {
                Text("Cancel keeps your current selection. Use a new name to save both.")
                Button("Select Saved Copy…") { confirming = true }
                    .confirmationDialog(
                        "Discard this import and select the saved copy?",
                        isPresented: $confirming, titleVisibility: .visible
                    ) {
                        Button("Recheck and Select", action: choose)
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text(profile.selectionWarning)
                    }
            }
        }
        .font(.callout).fixedSize(horizontal: false, vertical: true)
    }
}

// Present from the field's sheet even when the app has no key window.
private struct ImportFileButton: View {
    let label: String
    @Binding var file: URL?
    let client: ClientModel
    @State private var choosing = false

    var body: some View {
        Button(file == nil ? "Choose…" : "Replace…") { choosing = true }
            .accessibilityLabel(file == nil ? "Choose \(label)" : "Replace \(label)")
            .fileImporter(isPresented: $choosing, allowedContentTypes: [.data]) { result in
                switch result {
                case .success(let selected):
                    file = selected
                    client.issue = nil
                case .failure:
                    client.issue = .input
                }
            }
            .fileDialogMessage("Choose \(label.lowercased())")
    }
}
