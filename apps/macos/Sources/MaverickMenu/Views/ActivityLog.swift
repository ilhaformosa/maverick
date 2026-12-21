import SwiftUI

struct HistoryItem: Identifiable {
    let title: String
    let detail: String
    let event: Event
    let warning: Bool
    var id: UInt64 { event.sequence }

    var ago: String { Self.elapsed(event) }

    static func elapsed(_ event: Event) -> String {
        switch event.ageMs {
        case 0..<1000: "under 1s"
        case 1000..<60_000: "\(event.ageMs / 1000)s"
        case 60_000..<3_600_000: "\(event.ageMs / 60_000)m"
        default: "\(event.ageMs / 3_600_000)h"
        }
    }

    static func recent(_ report: Report) -> [HistoryItem] {
        var items: [HistoryItem] = []
        func add(_ event: Event?, _ title: String, _ detail: String, warning: Bool = false) {
            if let event {
                items.append(HistoryItem(title: title, detail: detail, event: event, warning: warning))
            }
        }
        let a = report.activity
        add(a.tcpRequested, "TCP request", "A local app requested a connection.")
        add(a.tcpAdmitted, "TCP accepted", report.tcp.lastAdmittedCarrier?.title ?? "Carrier unknown")
        add(
            a.tcpFailed, "TCP open failed", report.tcp.lastFailure?.help ?? "No additional detail.",
            warning: true)
        add(a.tcpFirstReply, "TCP reply", "A connection delivered its first response.")
        add(a.tcpIdleTimeout, "TCP idle timeout", "An inactive stream expired.")
        add(a.udpAdmitted, "UDP accepted", report.udp.lastRoute ?? "Carrier unknown")
        add(
            a.udpFailed, "UDP open failed", report.udp.lastFailure?.help ?? "No additional detail.",
            warning: true)
        add(a.udpFirstReply, "UDP reply", "A session received its first response.")
        add(a.h3Unavailable, "H3 unavailable", "No initial response. An eligible request can try H2.")
        add(a.h3CooldownSkip, "H3 cooldown", "A new request skipped H3 during the cooldown.")
        add(
            a.h3UdpUnsupported, "Peer lacked native UDP",
            "An eligible request can use reliable H2 before sending data.")
        return items.sorted { $0.id > $1.id }
    }
}

struct ActivityLog: View {
    let client: ClientModel

    var body: some View {
        if let report = client.report, let sample = client.sample {
            let items = HistoryItem.recent(report)
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(client.phase == .running ? "This session" : "Last session").font(.headline)
                    Spacer()
                    Text("Updated \(sample, format:.dateTime.month().day().hour().minute().second())")
                        .foregroundStyle(.secondary).monospacedDigit()
                }
                if client.phase == .stopped && !client.finalSample {
                    Label(
                        "The session ended before final totals were available.",
                        systemImage: "exclamationmark.triangle")
                }
                Text(
                    "Latest event of each kind, ordered by occurrence. Ages refer to the displayed update. Replies may belong to different requests."
                )
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if items.isEmpty {
                Label("No connection activity observed.", systemImage: "clock").foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 14) {
                ForEach(items) { item in
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: item.warning ? "exclamationmark.triangle" : "circle.fill")
                            .font(item.warning ? .body : .system(size: 7))
                            .foregroundStyle(item.warning ? Color.orange : Color.secondary)
                            .frame(width: 16, height: 16).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(item.title).fontWeight(.medium)
                            Text(item.detail).font(.callout).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text(item.ago).font(.callout).monospacedDigit().foregroundStyle(.secondary)
                    }.accessibilityElement(children: .combine)
                }
            }.accessibilityElement(children: .contain)
            Divider()
            VStack(alignment: .leading, spacing: 7) {
                Text("Transport details").font(.headline)
                DetailRow("TCP with a reply", value: String(report.tcp.flowsWithReply))
                DetailRow("TCP open failures", value: String(report.tcp.openFailures))
                DetailRow("UDP replies from targets", value: String(report.udp.targetReplies))
                DetailRow("Configured TCP", value: report.configured.tcpPreference.title)
                DetailRow("Allowed UDP", value: report.configured.udpAllowed.title)
                DetailRow("UDP delivered locally", value: String(report.udp.deliveredToSocket))
                DetailRow("UDP queue full", value: String(report.udp.queueFull))
                if report.udp.queueFull > 0 {
                    DetailRow("At UDP input", value: String(report.udp.ingressQueueFull))
                    DetailRow("In UDP sessions", value: String(report.udp.sessionQueueFull))
                }
                DetailRow("Reused H3 streams", value: String(report.h3Pool.streamsReused))
                if report.configured.tcpPreference == .auto {
                    DetailRow("H3 unavailable", value: String(report.automaticSelection.h3Unavailable))
                    DetailRow("H3 cooldown skips", value: String(report.automaticSelection.h3CooldownSkips))
                }
                if let datagrams = report.h3Datagrams {
                    DetailRow(
                        "H3 losses on finished connections",
                        value: datagrams.finishedTraffic ? String(datagrams.datagramsLost) : "No totals yet")
                    Text(
                        "Active connections can still have unreported packets. History cannot confirm current access."
                    )
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
        } else {
            ContentUnavailableView(
                "No session yet", systemImage: "waveform.path",
                description: Text(
                    "Start the proxy, then send a request through it from an app. Maverick does not test external destinations by itself."
                ))
        }
    }
}
