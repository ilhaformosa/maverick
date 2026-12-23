import SwiftUI
import UniformTypeIdentifiers

struct ImportView: View {
    @Bindable var client: ClientModel
    @Environment(\.dismiss) private var dismiss
    @State private var portable = false
    @State private var yaml: URL?
    @State private var linkFile: URL?
    @State private var link = ""
    @State private var credential: URL?
    @State private var issuer: URL?
    @State private var origin: URL?
    @State private var name = ""
    @State private var decoding = false
    @State private var requirements: LinkRequirements?
    @State private var checkedLink: Data?
    @State private var confirmed = false
    @State private var saveCopy = false
    @State private var freePorts = false
    @State private var socksPort = ""
    @State private var httpPort = ""
    @State private var dnsPort = ""
    @FocusState private var editingName: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title).font(.title2.bold())
            if let previous = client.updating {
                Text("Compare with “\(previous.name)”").foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let candidate = client.candidate {
                        Picker("After review", selection: $saveCopy) {
                            Text("Use Once").tag(false)
                            Text("Save on This Mac").tag(true)
                        }
                        .pickerStyle(.segmented)
                        if saveCopy {
                            Text(
                                "Save a separate copy with plaintext credentials in owner-only files. You can start it later."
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
                            if let duplicate = candidate.duplicateName {
                                Label(
                                    "Matches “\(duplicate)”. Cancel to reuse it or choose a new name to keep both.",
                                    systemImage: "doc.on.doc"
                                )
                                .font(.callout).fixedSize(horizontal: false, vertical: true)
                            }
                        } else {
                            Text(
                                "Start without saving a profile, credentials or history. Keep your original files to use it again."
                            )
                            .fixedSize(horizontal: false, vertical: true)
                            let ports = Ports(candidate.preview.identity.listeners)
                            if [ports.socks, ports.http, ports.dns].contains(where: { ($0 ?? 0) != 0 }) {
                                Toggle("Use automatic ports this time", isOn: $freePorts)
                            }
                        }
                        DetailRow("Source", value: candidate.source.label)
                        if let previous = candidate.previous, let changes = candidate.preview.identity.changes {
                            RevisionReview(previous: previous, proposed: candidate.preview, changes: changes)
                        }
                        ProfileSummary(preview: candidate.preview)
                        Text("Confirm these details with the operator before continuing.")
                            .fixedSize(horizontal: false, vertical: true)
                    } else if client.portRevision, let preview = client.preview {
                        PortFields(
                            socks: $socksPort, http: $httpPort, dns: $dnsPort,
                            current: preview.identity.listeners)
                    } else {
                        filePicker
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            if client.updating != nil && client.candidate != nil {
                Toggle("I verified the changes and trust this revision.", isOn: $confirmed)
                    .toggleStyle(.checkbox)
            }
            MessageBar(client: client)
            Divider()
            HStack {
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                    .disabled(client.busy || decoding)
                if client.candidate != nil {
                    Button("Back") {
                        confirmed = false
                        freePorts = false
                        saveCopy = false
                        client.discard()
                        client.issue = nil
                    }
                }
                Spacer()
                if client.busy || decoding { ProgressView().controlSize(.small) }
                if client.candidate != nil {
                    let allowed = client.canManage && (client.updating == nil || confirmed)
                    if saveCopy {
                        Button(client.updating == nil ? "Save Profile" : "Save Revision") {
                            if client.save(name: name, confirmed: confirmed) { dismiss() }
                        }.keyboardShortcut(.defaultAction)
                            .disabled(!allowed || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    } else {
                        Button("Start Once") {
                            if client.useOnce(confirmed: confirmed, freePorts: freePorts) { dismiss() }
                        }.buttonStyle(.borderedProminent).disabled(!allowed)
                    }
                } else {
                    Button("Review") { review() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canReview || decoding || client.busy)
                }
            }
        }.padding(24).frame(width: 550, height: 565)
            .onAppear {
                if client.portRevision, let current = client.preview?.identity.listeners {
                    let ports = Ports(current)
                    socksPort = String(ports.socks)
                    httpPort = String(ports.http ?? 0)
                    dnsPort = String(ports.dns ?? 0)
                }
            }
            .task(id: linkFile) { if portable { await readLink() } }
            .task(id: link) {
                guard portable, linkFile == nil else { return }
                do { try await Task.sleep(for: .milliseconds(220)) } catch { return }
                await readLink()
            }
            .onChange(of: link) { clearLink() }
            .onChange(of: linkFile) { clearLink() }
            .interactiveDismissDisabled(client.busy || decoding)
    }

    private var title: String {
        if client.candidate != nil { return "Review Profile" }
        if client.portRevision { return "Change Local Ports" }
        return client.updating == nil ? "Import Profile" : "Import Update"
    }

    private var canReview: Bool {
        if client.portRevision { return client.preview != nil }
        if portable {
            guard let requirements, credential != nil, checkedLink != nil else { return false }
            return (!requirements.outer || issuer != nil) && (!requirements.origin || origin != nil)
        }
        return yaml != nil
    }

    private var filePicker: some View {
        VStack(alignment: .leading, spacing: 16) {
            Picker("Profile format", selection: $portable) {
                Text("Client File").tag(false)
                Text("Portable Link or QR").tag(true)
            }.pickerStyle(.segmented).labelsHidden()
            if portable {
                choose("Link file or QR", file: $linkFile)
                if linkFile == nil {
                    SecureField("Or paste a portable v2 link", text: $link)
                        .textFieldStyle(.roundedBorder)
                }
                choose("Credential file", file: $credential)
                if let requirements {
                    if requirements.outer { choose("Server CA", file: $issuer) }
                    if requirements.origin { choose("Origin CA", file: $origin) }
                    Label(
                        requirements.outer || requirements.origin
                            ? "The certificates shown above are required. Use public PEM files."
                            : "No additional CA files are required.", systemImage: "doc.badge.gearshape"
                    )
                    .font(.callout).foregroundStyle(.secondary)
                }
                Text(
                    "Use the matching private credential from the same export. Choose a link file, a text QR from Maverick or a QR image. Decoding stays on this Mac."
                )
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
        .disabled(client.busy || decoding)
    }

    private func choose(_ label: String, file: Binding<URL?>) -> some View {
        HStack(spacing: 8) {
            Text(label).fontWeight(.medium)
            Spacer()
            if let current = file.wrappedValue {
                Text(current.lastPathComponent).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                Button {
                    file.wrappedValue = nil
                } label: {
                    Label("Clear \(label)", systemImage: "xmark.circle.fill").labelStyle(.iconOnly)
                }.buttonStyle(.plain)
            }
            ImportFileButton(label: label, file: file, client: client)
        }
    }

    private func clearLink() {
        requirements = nil
        checkedLink = nil
        credential = nil
        issuer = nil
        origin = nil
        client.issue = nil
    }

    private func readLink() async {
        guard linkFile != nil || !link.isEmpty else { return }
        decoding = true
        defer { decoding = false }
        do {
            let data: Data
            if let linkFile { data = try await PortableInput.read(linkFile) } else { data = Data(link.utf8) }
            let needed = try await client.library.core.linkRequirements(data)
            try Task.checkCancellation()
            requirements = needed
            checkedLink = data
        } catch {
            if !Task.isCancelled { client.issue = error as? LocalIssue ?? .input }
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
        } else if let data = checkedLink, let credential {
            client.prepare(.link(data, credential: credential, issuer: issuer, origin: origin))
        }
    }
}

// Present from the field's sheet even when the app has no key window.
private struct ImportFileButton: View {
    let label: String
    @Binding var file: URL?
    let client: ClientModel
    @State private var choosing = false

    var body: some View {
        Button("Choose…") { choosing = true }
            .accessibilityLabel("Choose \(label)")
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
