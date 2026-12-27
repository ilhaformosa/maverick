import SwiftUI

struct HistoryItem: Identifiable {
    let title: String
    let detail: String
    let event: Event
    let warning: Bool
    var id: UInt64 { event.sequence }

    static func recent(_ report: Report) -> [HistoryItem] {
        var items: [HistoryItem] = []
        func add(_ event: Event?, _ title: String, _ detail: String, warning: Bool = false) {
            if let event {
                items.append(HistoryItem(title: title, detail: detail, event: event, warning: warning))
            }
        }
        let a = report.activity
        add(a.localAccepted, "Local connection", "A SOCKS5 or HTTP listener accepted a connection.")
        add(
            a.localFailed, report.local.lastFailure?.title ?? "Local listener issue",
            report.local.lastFailure?.help ?? "No additional detail.", warning: true)
        add(
            a.dnsReply, "DNS relay reply",
            "The local socket accepted a response. Application DNS remains unverified.")
        add(a.tcpRequested, "TCP request", "A local app requested a connection.")
        add(a.tcpAdmitted, "TCP destination accepted", report.tcp.lastAdmittedCarrier?.title ?? "Carrier unknown")
        add(
            a.tcpFailed, "TCP open failed", report.tcp.lastFailure?.help ?? "No additional detail.",
            warning: true)
        add(a.tcpFirstReply, "TCP reply", "The first reply bytes were written locally. Check the full result in your app.")
        add(a.tcpReset, "TCP transfer reset", "The peer stopped a transfer. Check for a partial result in your app.", warning: true)
        add(
            a.tcpInterrupted, "TCP transfer interrupted",
            "Forwarding stopped unexpectedly. Verify any partial result in your app.", warning: true)
        add(a.tcpIdleTimeout, "TCP idle timeout", "An inactive stream expired.")
        add(a.udpAdmitted, "UDP session accepted", report.udp.lastRoute ?? "Carrier unknown")
        add(
            a.udpFailed, "UDP open failed", report.udp.lastFailure?.help ?? "No additional detail.",
            warning: true)
        add(a.udpFirstReply, "UDP target replied", "A response reached the proxy.")
        add(a.udpFirstDelivery, "UDP sent locally", "First successful local send for a session. An earlier reply may have stopped at the proxy.")
        add(a.h3Unavailable, "H3 unavailable", "Automatic mode could not connect over H3. Eligible requests can try H2.")
        add(a.h3CooldownSkip, "H3 cooldown", "A new connection skipped H3 during the 30-second pause.")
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
            if client.usingOnce {
                VStack(alignment: .leading, spacing: 6) {
                    Text("One-time activity").font(.headline).accessibilityAddTraits(.isHeader)
                    Text("Stopping clears these readings. For help, save a summary before stopping. It leaves out names, addresses and credentials.")
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Export Summary…") { client.saveReport() }
                        .disabled(!client.canExportSummary)
                }
                Divider()
            }
            if let entry = client.trafficCheck.entry, let ended = client.trafficCheck.endedAt {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Last check · \(entry.rawValue)").font(.headline).accessibilityAddTraits(.isHeader)
                    Text(ended.formatted(date: .abbreviated, time: .standard)).foregroundStyle(.secondary)
                    if let result = client.trafficCheck.result {
                        TrafficCheckResult(result: result, entry: entry, finished: true)
                    } else if case .incomplete(let reason) = client.trafficCheck.phase {
                        Text(reason.rawValue)
                    }
                }.fixedSize(horizontal: false, vertical: true)
                Divider()
            }
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(client.phase == .running ? "This session" : "Last session")
                        .font(.headline).accessibilityAddTraits(.isHeader)
                    Spacer()
                    if client.phase == .running {
                        Button {
                            client.refresh()
                        } label: {
                            Label("Refresh", systemImage: "arrow.clockwise")
                        }
                        .help("Read status from the local core (⌘ R)")
                    }
                }
                if let warning = client.earlierSessionWarning {
                    Label(warning, systemImage: "clock.badge.exclamationmark")
                        .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
                }
                if client.phase == .running {
                    TimelineView(.periodic(from: .now, by: 4)) { _ in
                        if client.summary(at: .now)?.stale == true {
                            Label("Status unavailable. Showing the last reading.", systemImage: "clock.badge.exclamationmark")
                                .foregroundStyle(.orange)
                        }
                        lastStatus(at: sample)
                    }
                } else {
                    lastStatus(at: sample)
                }
                DetailRow("Latest local reply", value: time(report.latestReply, at: sample))
                DetailRow("Last warning", value: time(items.first(where: \.warning)?.event, at: sample))
                if client.phase == .stopped && !client.finalSample {
                    Label(
                        "The session ended before final totals were available.",
                        systemImage: "exclamationmark.triangle")
                }
                Text(
                    "Latest event of each kind across all listeners, newest first. Requests can overlap. A reply does not prove that the transfer finished or that your app read it."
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
                        Text(item.event.date(at: sample).formatted(date: .omitted, time: .standard)).font(
                            .callout
                        ).monospacedDigit().foregroundStyle(.secondary)
                    }.accessibilityElement(children: .combine)
                }
            }.accessibilityElement(children: .contain)
            Divider()
            VStack(alignment: .leading, spacing: 7) {
                Text("Local activity").font(.headline).accessibilityAddTraits(.isHeader)
                DetailRow("SOCKS5 connections", value: String(report.local.socksAccepted))
                DetailRow("HTTP connections", value: String(report.local.httpAccepted))
                DetailRow(
                    "Incomplete or invalid handshakes · SOCKS5 / HTTP",
                    value: "\(report.local.socksInvalid) / \(report.local.httpInvalid)"
                )
                DetailRow("Handshake timeouts", value: String(report.local.handshakeTimeouts))
                DetailRow("Capacity refusals", value: String(report.local.capacity))
                DetailRow("Invalid UDP datagrams", value: String(report.local.udpInvalid))
                DetailRow(
                    "UDP receive / send errors",
                    value: "\(report.local.udpReceiveErrors) / \(report.local.udpSendErrors)")
                if report.configured.localDnsRelay {
                    DetailRow(
                        "DNS requests / replies / failures",
                        value:
                            "\(report.local.dnsRequests) / \(report.local.dnsReplies) / \(report.local.dnsFailures)"
                    )
                }
                Divider()
                Text("Transport details").font(.headline).accessibilityAddTraits(.isHeader)
                if let socks = report.local.socksTcp, let http = report.local.httpTcp {
                    listener("SOCKS5", socks)
                    listener("HTTP CONNECT", http)
                } else {
                    Text("Earlier reports do not separate TCP replies by listener.").font(.callout)
                }
                DetailRow("TCP requests", value: String(report.tcp.requests))
                DetailRow("Active TCP relays", value: String(report.tcp.activeRelays))
                DetailRow(
                    "Last TCP / UDP route",
                    value:
                        "\(report.tcp.lastAdmittedCarrier?.title ?? "None") / \(report.udp.lastRoute ?? "None")"
                )
                DetailRow("TCP with a reply", value: String(report.tcp.flowsWithReply))
                DetailRow("TCP open failures", value: String(report.tcp.openFailures))
                if let ends = report.tcp.relayEnds {
                    DetailRow("Orderly TCP endings", value: String(ends.graceful))
                    DetailRow("Resets / interruptions", value: "\(ends.reset) / \(ends.interrupted)")
                    DetailRow("Of those, after a reply", value: String(ends.failuresAfterReply))
                    DetailRow("Idle expirations / cancellations", value: "\(ends.idleTimeouts) / \(ends.cancelled)")
                    Text("Stopping the proxy can cancel active transfers. Confirm complete delivery in your app.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                } else {
                    Text("TCP ending totals are unavailable from this core.").font(.callout)
                }
                DetailRow("Configured TCP", value: report.configured.tcpPreference.title)
                DetailRow("Allowed UDP", value: report.configured.udpAllowed.title)
                DetailRow("UDP requests received", value: String(report.udp.received))
                DetailRow("UDP open failures", value: String(report.udp.openFailures))
                DetailRow("UDP requests too large", value: String(report.udp.oversize))
                DetailRow("UDP session limit reached", value: String(report.udp.sessionLimit))
                DetailRow("UDP session closed", value: String(report.udp.sessionClosed))
                DetailRow("UDP replies at proxy", value: String(report.udp.targetReplies))
                DetailRow("UDP sent locally", value: String(report.udp.deliveredToSocket))
                DetailRow("UDP replies too large", value: String(report.udp.replyOversize))
                DetailRow("UDP queue drops", value: String(report.udp.queueFull))
                if report.udp.queueFull > 0 {
                    DetailRow("At UDP input", value: String(report.udp.ingressQueueFull))
                    if report.udp.ingressQueueFull > 0 {
                        DetailRow("Input drops at message limit", value: report.udp.ingressSlotsFull.map(String.init) ?? "Unknown")
                        DetailRow("Input drops at byte limit", value: report.udp.ingressBytesFull.map(String.init) ?? "Unknown")
                    }
                    DetailRow("In UDP sessions", value: String(report.udp.sessionQueueFull))
                    Text("Some UDP messages could not be queued. Reduce bursts in the sending app and check which messages arrived.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                if report.h3Pool.connectionsCreated > 0 || report.configured.tcpPreference == .auto {
                    DetailRow("New H3 connections", value: String(report.h3Pool.connectionsCreated))
                    DetailRow("Streams on reused H3 connections", value: String(report.h3Pool.streamsReused))
                    if report.h3Pool.idleReplacements > 0 {
                        DetailRow("Silent H3 connections retired", value: String(report.h3Pool.idleReplacements))
                        Text("A replacement can also time out. Check the next request in your app. These totals cannot identify which request recovered.")
                            .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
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

    @ViewBuilder private func listener(_ name: String, _ tcp: ListenerTCP) -> some View {
        DetailRow(
            name + " TCP requests / replies / open failures",
            value: "\(tcp.requests) / \(tcp.flowsWithReply) / \(tcp.openFailures)")
        if tcp.requests > 0 {
            DetailRow(
                "\(name) latest request #\(tcp.requests)",
                value: tcp.latestResult?.title(finished: true) ?? "State unavailable from this core")
        }
        if let number = tcp.newestLocalWriteErrorRequest, number > 0 {
            Text("\(name) #\(number) was accepted remotely. The local connection confirmation failed.")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
        }
        if tcp.handshakeRecoveryPending == true {
            Text("Check a new TCP connection on \(name) after the handshake issue.").font(.callout)
        }
        if let ends = tcp.relayEnds, ends.reset > 0 || ends.interrupted > 0 {
            DetailRow(
                name + " resets / interruptions / failures after reply",
                value: "\(ends.reset) / \(ends.interrupted) / \(ends.failuresAfterReply)")
        }
        if tcp.newestAdmittedRequest > 0, let path = tcp.newestAdmittedPath {
            DetailRow("\(name) admitted #\(tcp.newestAdmittedRequest)", value: path.title)
        }
        if tcp.requests > 0 {
            DetailRow(
                "\(name) highest request with a TCP reply",
                value: tcp.newestRepliedRequest > 0 ? "#\(tcp.newestRepliedRequest)" : "None")
        }
        if tcp.newestFailedRequest > 0, let path = tcp.newestFailurePath {
            DetailRow("\(name) failed #\(tcp.newestFailedRequest)", value: path.title)
        }
        if tcp.newestFailedRequest > 0, let reason = tcp.newestFailureReason {
            Text("\(name) request #\(tcp.newestFailedRequest) failed. \(reason.help)")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func lastStatus(at sample: Date) -> some View {
        DetailRow(
            "Last status read",
            value: (client.latest?.time ?? sample).formatted(date: .abbreviated, time: .standard))
    }

    private func time(_ event: Event?, at sample: Date) -> String {
        event?.date(at: sample).formatted(date: .abbreviated, time: .standard) ?? "No record"
    }
}
