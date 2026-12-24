import SwiftUI

struct Welcome: View {
    let client: ClientModel
    var body: some View {
        ScrollView {
            VStack(spacing: 19) {
                LibraryNotice(client: client).frame(maxWidth: 485)
                Spacer(minLength: 22)
                BrandMark().frame(width: 92, height: 92).accessibilityHidden(true)
                VStack(spacing: 8) {
                    Text("Maverick").font(.system(size: 34, weight: .semibold, design: .rounded))
                    Text(
                        "Set up one app at a time.\nYour Mac’s network settings stay as they are."
                    )
                    .multilineTextAlignment(.center).foregroundStyle(.secondary)
                    .font(.title3).lineSpacing(3)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) { actions }.fixedSize(horizontal: true, vertical: false)
                    VStack(spacing: 10) { actions }
                }
                .controlSize(.large)
                if !client.importing && (client.issue != nil || client.notice != nil) {
                    MessageBar(client: client).frame(maxWidth: 470)
                } else {
                    Text("A local check uses temporary access on this Mac. No server or profile is needed.")
                        .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
                VStack(alignment: .leading, spacing: 9) {
                    Label("Import a client file or a portable link.", systemImage: "1.circle")
                    Label("Confirm the server details. Choose Use Once to try it.", systemImage: "2.circle")
                    Label("Start the proxy, then choose Use in an App.", systemImage: "3.circle")
                }
                .fixedSize(horizontal: false, vertical: true).foregroundStyle(.secondary)
                Spacer(minLength: 16)
                Text("Experimental  ·  Core \(client.library.core.version)  ·  Available from the menu bar")
                    .font(.caption).foregroundStyle(.secondary)
            }
            .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder private var actions: some View {
        Button {
            client.beginImport()
        } label: {
            Label(client.libraryReady ? "Import Profile…" : "Use a File Once…", systemImage: "tray.and.arrow.down")
        }
        .buttonStyle(.borderedProminent).disabled(!client.canImport)
        Button {
            client.practice()
        } label: {
            if client.busy && !client.importing {
                HStack {
                    ProgressView().controlSize(.small)
                    Text("Checking…")
                }
            } else {
                Label("Run Local Check", systemImage: "stethoscope")
            }
        }.disabled(client.busy)
    }
}
