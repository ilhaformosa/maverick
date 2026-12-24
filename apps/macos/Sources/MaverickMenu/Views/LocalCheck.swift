import SwiftUI

struct LocalCheck: View {
    @Bindable var client: ClientModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Label("Local Check", systemImage: "stethoscope").font(.title2.bold())
                Spacer()
                if client.busy { ProgressView().controlSize(.small) }
            }
            Text(
                "Uses a temporary server on this Mac. It checks server credentials. Your own server and profile are untouched. Local apps need no proxy login."
            )
            .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 9) {
                    DetailRow("Bundled core", value: client.library.core.version)
                    DetailRow("Profile library", value: client.libraryAccessFailed
                        ? "Check folder or index access" : (client.libraryReady ? "Available" : "Needs repair"))
                    if client.busy {
                        Text("Checking local paths…").foregroundStyle(.secondary)
                    } else if client.issue != nil {
                        Text(client.issue?.help ?? "").foregroundStyle(.orange)
                        Text(
                            "Missing or incomplete checks have no result. Check temporary storage and local access, then try again."
                        )
                    } else {
                        Label("All local paths passed", systemImage: "checkmark.circle.fill")
                            .foregroundStyle(.teal).font(.headline)
                    }
                    if !client.practiceChecks.isEmpty {
                        GroupBox {
                            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 8) {
                                GridRow {
                                    Text("Practice").fontWeight(.medium)
                                    ForEach(routes, id: \.self) { route in
                                        Text(route.title).fontWeight(.medium)
                                    }
                                }
                                Divider()
                                ForEach(steps, id: \.self) { step in
                                    GridRow {
                                        Text(step.title)
                                        ForEach(routes, id: \.self) { route in
                                            result(step, route)
                                        }
                                    }
                                }
                            }.padding(10).frame(maxWidth: .infinity)
                        }
                        Text(
                            "Only H2 supports this DNS relay. Practice uses a local responder."
                        )
                        .font(.callout).foregroundStyle(.secondary)
                    }
                    Divider()
                    Text(
                        "Next, check a profile offline. Start the proxy and try a request from your app."
                    )
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack {
                if client.busy {
                    Button("Cancel Check") { client.cancelPractice() }.keyboardShortcut(.cancelAction)
                } else {
                    Button("Check Again") { client.practice() }
                }
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction).disabled(client.busy)
            }
        }.padding(24).frame(minWidth: 430, idealWidth: 560, minHeight: 420, idealHeight: 565)
            .interactiveDismissDisabled(client.busy)
    }

    private let routes: [Carrier] = [.h2, .h3, .auto]
    private let steps: [PathResult.Step] = [.login, .tcp, .session, .udp, .http, .dns, .shutdown]

    @ViewBuilder private func result(_ step: PathResult.Step, _ route: Carrier) -> some View {
        if let item = client.practiceChecks.first(where: { $0.route == route && $0.path == step }) {
            Image(systemName: item.ok ? "checkmark.circle.fill" : "xmark.circle.fill")
                .foregroundStyle(item.ok ? Color.teal : Color.orange)
                .accessibilityLabel("\(route.title) \(step.title) · \(item.ok ? "Passed" : "Failed")")
        } else if step == .dns && route != .h2 {
            Text("—").accessibilityLabel("Unavailable")
        } else {
            Text("Untested").font(.caption)
        }
    }
}
