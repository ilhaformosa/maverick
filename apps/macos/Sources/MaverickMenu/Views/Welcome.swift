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
                HStack(spacing: 12) {
                    Button {
                        client.beginImport()
                    } label: {
                        Label("Import Profile…", systemImage: "tray.and.arrow.down")
                    }
                    .buttonStyle(.borderedProminent).disabled(!client.canManage)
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
                .controlSize(.large)
                if !client.importing && (client.issue != nil || client.notice != nil) {
                    MessageBar(client: client).frame(maxWidth: 470)
                } else {
                    Text("No profile yet? Try the local check with temporary access on this Mac.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                VStack(alignment: .leading, spacing: 10) {
                    Label("Import a private file or a link and its matching credential.", systemImage: "1.circle")
                    Label("Check the server with your provider, then start the proxy.", systemImage: "2.circle")
                    Label(
                        "Choose Use in an App to copy the port and check for a reply.",
                        systemImage: "3.circle")
                }.foregroundStyle(.secondary)
                Spacer(minLength: 20)
                Text("Experimental  ·  Core \(client.library.core.version)  ·  Available from the menu bar")
                    .font(.caption).foregroundStyle(.secondary)
            }
            .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
