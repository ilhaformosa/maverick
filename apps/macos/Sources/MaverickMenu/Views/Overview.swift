import SwiftUI

struct Overview: View {
    let client: ClientModel

    var body: some View {
        if let ports = client.listeners {
            GroupBox {
                VStack(alignment: .leading, spacing: 8) {
                    address("SOCKS5", ports.socks)
                    if let http = ports.http {
                        Divider()
                        address("HTTP CONNECT", http)
                    }
                    if let dns = ports.dns {
                        Divider()
                        address("DNS relay", dns)
                    }
                }.padding(8)
            }
            Text(
                "Use this address in your app and try a request. Listening only confirms local startup. Counts combine all apps."
            )
            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if let report = client.report, let sample = client.sample {
                Evidence(report: report, sample: sample).accessibilityElement(children: .contain)
            }
        } else if let preview = client.preview {
            ProfileSummary(preview: preview)
            if client.phase == .stopped {
                Text(
                    "Start the proxy to get its local address. Server identity and access are checked when requests arrive."
                )
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                if client.report != nil {
                    Label("See Activity for the last session.", systemImage: "clock")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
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
                        value: rootLabel(custom: preview.trust.originCa, pin: preview.trust.originPin))
                }
                DetailRow(
                    "Server trust", value: rootLabel(custom: preview.trust.outerCa, pin: preview.trust.outerPin)
                )
                Divider()
                DetailRow("Route", value: preview.policy.intermediary.title)
                DetailRow("TCP preference", value: preview.policy.tcpPreference.title)
                DetailRow("Allowed UDP", value: preview.policy.udpAllowed.title)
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

    private func rootLabel(custom: Bool, pin: Bool) -> String {
        (custom ? "Custom CA" : "Default roots") + (pin ? " + certificate pin" : "")
    }
}

struct Evidence: View {
    let report: Report
    let sample: Date

    var body: some View {
        let activity = report.activity
        VStack(alignment: .leading, spacing: 12) {
            Text("Observed this session").font(.headline)
            flow(
                title: "Connections (TCP)", icon: "arrow.left.arrow.right",
                route: report.tcp.lastAdmittedCarrier?.title,
                opened: activity.tcpAdmitted, failed: activity.tcpFailed, issue: report.tcp.lastFailure,
                evidence: "\(report.tcp.activeRelays) active · \(report.tcp.flowsWithReply) with a reply",
                requested: activity.tcpRequested, reply: activity.tcpFirstReply,
                pending: activity.tcpRequested != nil)
            Divider()
            flow(
                title: "Packets (UDP)", icon: "circle.grid.2x2", route: report.udp.lastRoute,
                opened: activity.udpAdmitted, failed: activity.udpFailed, issue: report.udp.lastFailure,
                evidence: "\(report.udp.received) received · \(report.udp.targetReplies) replies from targets",
                requested: nil, reply: activity.udpFirstReply, pending: report.udp.received > 0)
        }
    }

    private func flow(
        title: String, icon: String, route: String?, opened: Event?, failed: Event?,
        issue: OpenIssue?, evidence: String, requested: Event?, reply: Event?, pending: Bool
    ) -> some View {
        let recentFailure = failed?.follows(opened) ?? false
        return VStack(alignment: .leading, spacing: 5) {
            HStack {
                Label(title, systemImage: icon).fontWeight(.medium)
                Spacer()
                if recentFailure {
                    Label("Last open failed", systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                } else if let route {
                    Text("Last admitted via \(route)")
                } else {
                    Text(pending ? "No admission yet" : "No requests yet").foregroundStyle(.secondary)
                }
            }
            if recentFailure, let issue {
                Text(issue.help).fixedSize(horizontal: false, vertical: true)
            }
            Text(evidence).font(.callout).foregroundStyle(.secondary)
            if let last = [opened, failed, requested, reply].compactMap({ $0 }).max(by: {
                $0.sequence < $1.sequence
            }) {
                let kind =
                    last.sequence == reply?.sequence
                    ? "First reply"
                    : (last.sequence == failed?.sequence
                        ? "Open failed"
                        : (last.sequence == requested?.sequence ? "Request observed" : "Open accepted"))
                let occurred = sample.addingTimeInterval(-Double(last.ageMs) / 1000)
                Text(
                    "Latest event · \(kind) · \(occurred, format:.dateTime.month().day().hour().minute().second())"
                )
                .font(.caption).foregroundStyle(.secondary)
            }
        }.accessibilityElement(children: .combine)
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
