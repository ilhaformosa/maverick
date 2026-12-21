import SwiftUI

struct Welcome: View {
    let client: ClientModel
    var body: some View {
        VStack(spacing: 22) {
            Spacer()
            BrandMark().frame(width: 92, height: 92).accessibilityHidden(true)
            VStack(spacing: 8) {
                Text("Maverick").font(.system(size: 34, weight: .semibold, design: .rounded))
                Text(
                    "Use a private proxy in the apps you choose.\nYour Mac’s network settings stay as they are."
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
                Text("No profile yet? The local check uses a temporary server on this Mac.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            Spacer()
            Text("Experimental  ·  Core \(client.library.core.version)  ·  Available from the menu bar")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
