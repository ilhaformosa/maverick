import SwiftUI

struct Welcome: View {
    let client: ClientModel
    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                LibraryNotice(client: client).frame(maxWidth: 485)
                Spacer(minLength: 6)
                BrandMark().frame(width: 82, height: 82).accessibilityHidden(true)
                VStack(spacing: 8) {
                    Text("Maverick").font(.system(size: 34, weight: .semibold, design: .rounded))
                        .accessibilityAddTraits(.isHeader)
                    Text(
                        "Set up one app at a time.\nYour Mac’s network settings stay as they are."
                    )
                    .multilineTextAlignment(.center).foregroundStyle(.secondary)
                    .font(.title3).lineSpacing(3)
                }
                // Keep a single set of buttons in the keyboard focus loop
                // while a sheet changes their enabled state.
                VStack(spacing: 10) { actions }
                .controlSize(.large)
                if !client.importing && (client.issue != nil || client.notice != nil) {
                    MessageBar(client: client).frame(maxWidth: 470)
                } else {
                    Text("No profile yet? Run Local Check to try Maverick on this Mac without a server.")
                        .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
                VStack(alignment: .leading, spacing: 9) {
                    Label("Import a trusted profile for an offline check.", systemImage: "1.circle")
                    Label("Review the details and choose Start Once (⌘ Return).", systemImage: "2.circle")
                    Label("Choose Use in an App (⌘ U). Check the reply in that app.", systemImage: "3.circle")
                }
                .fixedSize(horizontal: false, vertical: true).foregroundStyle(.secondary)
                Spacer(minLength: 16)
                BuildLabel(core: client.library.core.version)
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
        .buttonStyle(.borderedProminent).disabled(!client.canOpenProfileSheet)
        .help("Review a client file, link or QR code (⌘ I)")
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
            .help("Test with a temporary server on this Mac (⌘ K)")
    }
}
