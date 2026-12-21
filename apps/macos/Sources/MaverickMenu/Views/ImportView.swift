import SwiftUI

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
    @FocusState private var editingName: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(client.candidate == nil ? "Import Profile" : "Review Profile").font(.title2.bold())
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let candidate = client.candidate {
                        TextField("Profile name", text: $name, prompt: Text("A name you’ll recognize"))
                            .textFieldStyle(.roundedBorder).controlSize(.large)
                            .focused($editingName)
                            .onAppear {
                                if name.isEmpty { name = client.catalog.suggestedName }
                                editingName = true
                            }
                        if let duplicate = candidate.duplicateName {
                            Label(
                                "This copy matches “\(duplicate)”. Cancel to reuse it or choose a new name to keep both.",
                                systemImage: "doc.on.doc"
                            )
                            .font(.callout).fixedSize(horizontal: false, vertical: true)
                        }
                        DetailRow("Source", value: candidate.source.label)
                        ProfileSummary(preview: candidate.preview)
                        Text(
                            "Confirm these details with the operator. Your private copy includes credentials and public certificates. Existing profiles stay available."
                        )
                        .fixedSize(horizontal: false, vertical: true)
                    } else {
                        filePicker
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(2)
            }
            MessageBar(client: client)
            Divider()
            HStack {
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                    .disabled(client.busy || decoding)
                if client.candidate != nil {
                    Button("Back") {
                        client.discard()
                        client.issue = nil
                    }
                }
                Spacer()
                if client.busy || decoding { ProgressView().controlSize(.small) }
                if client.candidate != nil {
                    Button("Save Profile") {
                        if client.save(name: name) { dismiss() }
                    }.keyboardShortcut(.defaultAction)
                        .disabled(
                            !client.canManage || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                } else {
                    Button("Review") { review() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canReview || decoding || client.busy)
                }
            }
        }.padding(24).frame(width: 530, height: 560)
            .interactiveDismissDisabled(client.busy || decoding)
    }

    private var canReview: Bool {
        if portable { return credential != nil && (!link.isEmpty || linkFile != nil) }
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
                DisclosureGroup("Additional public CA files") {
                    VStack(spacing: 10) {
                        choose("Server CA", file: $issuer)
                        choose("Origin CA", file: $origin)
                    }.padding(.top, 8)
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
                "Only apps you configure use this proxy. System networking stays unchanged.",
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
            Button("Choose…") {
                Task {
                    if let selected = await Files.choose("Choose \(label.lowercased())") {
                        file.wrappedValue = selected
                        client.issue = nil
                    }
                }
            }.accessibilityLabel("Choose \(label)")
        }
    }

    private func review() {
        if !portable, let yaml {
            client.prepare(.yaml(yaml))
            return
        }
        guard let credential else { return }
        decoding = true
        Task {
            defer { decoding = false }
            do {
                let data: Data
                if let linkFile {
                    data = try await PortableInput.read(linkFile)
                } else {
                    data = Data(link.utf8)
                }
                client.prepare(.link(data, credential: credential, issuer: issuer, origin: origin))
            } catch { client.issue = error as? LocalIssue ?? .input }
        }
    }
}
