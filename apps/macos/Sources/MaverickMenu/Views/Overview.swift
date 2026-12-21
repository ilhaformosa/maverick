import SwiftUI

struct Overview: View {
    let client: ClientModel

    var body: some View {
        if let ports = client.listeners {
            TimelineView(.periodic(from: .now, by: 8)) { _ in
                if let report = client.report, let sample = client.sample, let read = client.latest?.time {
                    SessionEvidence(
                        summary: SessionSummary(report: report, sample: sample, read: read, now: .now))
                }
            }
            GroupBox {
                VStack(alignment: .leading, spacing: 10) {
                    address("SOCKS5", ports.socks)
                    if let http = ports.http {
                        Divider()
                        address("HTTP CONNECT", http)
                    }
                    if let dns = ports.dns {
                        Divider()
                        address("DNS relay", dns)
                    }
                    if client.temporary || client.changedPorts
                        || client.preview.map({ Ports($0.identity.listeners).automatic }) == true
                    {
                        Label(
                            client.temporary
                                ? "Temporary ports for this start only. Check them again next time."
                                : (client.changedPorts
                                    ? "Ports have changed. Update your app’s settings."
                                    : "Automatic ports can change on restart."), systemImage: "clock"
                        )
                        .font(.callout).fixedSize(horizontal: false, vertical: true)
                    }
                }.padding(8)
            }
            HStack {
                Button {
                    client.guide = true
                } label: {
                    Label("Use in an App…", systemImage: "square.on.square")
                }.buttonStyle(.borderedProminent).help("Copy a host or port and set up one app (⌘ U)")
                Spacer()
                Button("View Activity") { client.showActivity = true }
            }
            Text(
                "Only configured apps use these listeners. Counts combine apps. A reply confirms one exchange. Application DNS remains unverified."
            )
            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        } else if let preview = client.preview {
            if client.phase == .stopped {
                if client.issue == .addressInUse {
                    Text("Try free ports once or save different ports in a new revision.")
                    Button("Change Ports…") {
                        if let item = client.catalog.selected {
                            client.beginImport(updating: item, ports: true)
                        }
                    }.disabled(!client.canManage)
                } else if client.issue == nil {
                    Label("Profile checked offline", systemImage: "checkmark.circle")
                        .font(.headline)
                    Text(
                        "Start the proxy, then choose Use in an App. The server is checked when you send a request."
                    )
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                if client.report != nil {
                    Label(
                        "Restore your app’s settings if you’re finished. See Activity for the last session.",
                        systemImage: "clock"
                    )
                    .font(.callout).foregroundStyle(.secondary)
                }
            }
            ProfileSummary(preview: preview)
        } else if !client.busy {
            ContentUnavailableView(
                "Choose a profile", systemImage: "doc.text",
                description: Text(
                    "Select a saved profile or import a new one. Deselecting keeps its files and credentials."))
        }
    }

    private func address(_ name: String, _ address: String) -> some View {
        HStack {
            Text(name).fontWeight(.medium)
            Spacer()
            Text(address).monospaced().textSelection(.enabled)
            Button {
                client.copyAddress(address)
            } label: {
                Label("Copy \(name) address", systemImage: "doc.on.doc").labelStyle(.iconOnly)
            }.buttonStyle(.borderless).help("Copy \(name) address")
        }
    }
}

struct DetailRow: View {
    let name: String
    let value: String

    init(_ name: String, value: String) {
        self.name = name
        self.value = value
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(name).foregroundStyle(.secondary)
            Spacer(minLength: 0)
            Text(value).multilineTextAlignment(.trailing).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }.accessibilityElement(children: .ignore)
            .accessibilityLabel(name).accessibilityValue(value)
    }
}

struct ProfileSummary: View {
    let preview: Preview
    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                DetailRow("Server", value: preview.identity.address)
                DetailRow("Certificate name", value: preview.identity.name)
                if let origin = preview.identity.origin {
                    DetailRow("Protected origin", value: origin)
                    DetailRow(
                        "Origin trust",
                        value: (preview.trust.originCa ? "Supplied CA only" : "Built-in WebPKI roots")
                            + " + pin")
                }
                DetailRow(
                    "Server trust", value: preview.trust.roots.label + (preview.trust.outerPin ? " + pin" : "")
                )
                Divider()
                DetailRow("Route", value: preview.policy.intermediary.title)
                DetailRow("TCP preference", value: preview.policy.tcpPreference.title)
                DetailRow("Allowed UDP", value: preview.policy.udpAllowed.title)
                DetailRow(
                    "Key exchange",
                    value: preview.identity.keyExchange == "require_hybrid"
                        ? "Hybrid required" : "Hybrid preferred")
                DetailRow("Channel binding", value: preview.identity.bindingRequired ? "Required" : "Optional")
                DetailRow("Local DNS relay", value: preview.policy.localDnsRelay ? "Enabled" : "Off")
                if preview.policy.intermediary == .terminating {
                    Label(
                        "Only continue if you trust the intermediary with the tunnel contents.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                }
                Text("Checked locally. Server identity still unverified.")
                    .font(.callout).foregroundStyle(.secondary).padding(.top, 2)
            }.padding(10).accessibilityElement(children: .contain)
        }
    }

}

struct SessionEvidence: View {
    let summary: SessionSummary
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if summary.stale {
                Label(
                    "Status reads are overdue. Refresh or restart the proxy.",
                    systemImage: "clock.badge.exclamationmark"
                )
                .foregroundStyle(.orange)
            } else if let problem = summary.currentLocalIssue {
                Label(problem.title, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                Text(problem.help).font(.callout).fixedSize(horizontal: false, vertical: true)
            } else if summary.report.activity.localAccepted != nil
                && summary.report.activity.tcpRequested == nil && summary.report.udp.received == 0
            {
                Text("A local app made contact. No complete proxy request has been observed.")
            }
            flow("TCP", summary.tcp)
            flow("UDP", summary.udp)
            Text("Last status read · \(summary.read.formatted(date: .omitted, time: .standard))")
                .font(.caption).foregroundStyle(.secondary).monospacedDigit()
        }
    }

    private func flow(_ label: String, _ flow: SessionSummary.Flow) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label).fontWeight(.medium)
                Spacer()
                Text(flow.text).foregroundStyle(flow.warning ? Color.orange : Color.primary)
                    .multilineTextAlignment(.trailing)
            }
            if let detail = flow.detail {
                Text(detail).font(.callout).foregroundStyle(.secondary)
            }
        }.fixedSize(horizontal: false, vertical: true).accessibilityElement(children: .combine)
    }
}

struct PrivacyInfo: View {
    let policy: Policy?
    var body: some View {
        paragraph(
            "scope", "Only apps you configure",
            "Use the local SOCKS5 address in each app you choose. Other traffic and system routing stay as they are."
        )
        paragraph(
            "globe", "Name lookups",
            "Ask your app to forward names through SOCKS5. Local lookups can leave the proxy path. Maverick cannot verify an app’s DNS choices."
        )
        paragraph(
            "eye", "What others can see",
            "The server sees destinations and plaintext content. Use HTTPS. Observers can see timing and volume."
        )
        if let policy, policy.intermediary != .none {
            paragraph(
                "network", "Intermediary",
                policy.intermediary == .protected
                    ? "Inner TLS is required. Timing, volume and the origin name can remain visible."
                    : "The intermediary can read the tunnel contents. Confirm you trust it before starting.")
        }
        paragraph(
            "folder", "Private files",
            "Profiles include plaintext credentials in an owner-only folder on this Mac. Deselecting keeps those files. Only export the prepared summary for troubleshooting."
        )
    }

    private func paragraph(_ symbol: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: symbol).font(.title3).foregroundStyle(.secondary).frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(detail).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}
