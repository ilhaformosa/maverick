import AppKit
import Combine
import SwiftUI

struct AppTrafficCheck: View {
    let client: ClientModel
    let entry: ActivityCheck.Entry
    let reveal: () -> Void
    private var window: TrafficCheckWindow { client.trafficCheck }
    private var observed: ActivityCheck.Entry { window.entry ?? entry }

    private var startTitle: String {
        guard let previous = window.entry else { return "Start 45s Check" }
        return previous == entry ? "Check Again" : "Check \(entry.rawValue)"
    }

    private var status: String {
        switch window.phase {
        case .ready: "Check for traffic"
        case .preparing: "Reading local status…"
        case .watching(let remaining): "\(remaining)s remaining"
        case .finishing: "Reading final status…"
        case .complete(let elapsed): "Check complete · \(elapsed)s including final read"
        case .incomplete(let reason): reason.rawValue
        }
    }

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .top) {
                    Text("\(observed.rawValue) · \(status)").font(.headline).monospacedDigit()
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Spacer()
                    if window.phase.running {
                        Button("End Check") { client.trafficCheck.end(.user) }
                    } else {
                        Button(startTitle) {
                            guard client.availableListeners != nil else { return }
                            client.trafficCheck.begin(for: entry)
                            reveal()
                        }.buttonStyle(.borderedProminent).disabled(client.availableListeners == nil)
                            .accessibilityHint("Check \(entry.rawValue) for 45 seconds.")
                    }
                }
                if let ended = window.endedAt {
                    Text("Last check ended \(ended.formatted(date: .abbreviated, time: .standard)).")
                        .font(.callout).foregroundStyle(.secondary)
                }
                if let result = window.result {
                    TrafficCheckResult(result: result, entry: observed, finished: !window.phase.running)
                }
                Text(
                    "Watches local activity only. No test traffic is sent. Apps can share a listener. App identity and DNS choices remain unknown."
                )
                .font(.callout).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true).padding(6)
        }
        .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.willSleepNotification)) {
            _ in
            client.trafficCheck.end(.sleep)
        }
        .onChange(of: window.phase) { previous, phase in
            if previous == .preparing, case .watching = phase {
                AccessibilityNotification.Announcement(
                    "Checking \(observed.rawValue). Switch to your app and open a new connection."
                ).post()
            } else if previous.running, window.endedAt != nil {
                AccessibilityNotification.Announcement("\(observed.rawValue). \(status)").post()
            }
        }
        .task(id: window.activeID) { [id = window.activeID] in
            guard let id else { return }
            while window.activeID == id && !Task.isCancelled {
                let sample: Report?
                if window.phase == .preparing || window.phase == .finishing {
                    sample = await client.readingForCheck()
                } else {
                    do { try await Task.sleep(for: .seconds(1)) } catch { return }
                    sample = client.availableListeners == nil ? nil : client.latest?.report
                }
                guard !Task.isCancelled, window.activeID == id else { return }
                client.trafficCheck.read(sample)
            }
        }
    }
}

// Both views use the observed listener and frozen check, even if a later
// failure has already replaced the session's most recent error.
struct TrafficCheckResult: View {
    let result: ActivityCheck
    let entry: ActivityCheck.Entry
    let finished: Bool

    var body: some View {
        if let number = result.requestNumber {
            Text("TCP #\(number) · \(result.tcp.title(finished: finished))").fontWeight(.medium)
        } else {
            Text(result.tcp.title(finished: finished)).fontWeight(.medium)
        }
        if result.sawHandshakeIssue && (result.tcp == .waiting || result.tcp == .contact) {
            Text("Match the proxy type and \(entry.rawValue) port in your app, then open a fresh connection.")
        } else if result.udp != nil && (result.tcp == .waiting || result.tcp == .contact) {
            Text("For a TCP check, open a fresh connection.")
        } else {
            Text(result.tcp.guidance(finished: finished, stateKnown: result.requestNumber != nil))
        }
        if let reason = result.mixedOpenFailure {
            Text("\(entry.rawValue) open failure · \(reason.help)")
        }
        if let number = result.writeErrorRequest, number != result.requestNumber {
            Text("\(entry.rawValue) #\(number) was accepted remotely but local confirmation failed.")
        }
        if result.sawInterruption, result.tcp != .interrupted, result.tcp != .partialReply {
            Text("A new \(entry.rawValue) transfer was reset or interrupted. Check the result in your app.")
        }
        if result.sawHandshakeIssue {
            Text("A local \(entry.rawValue) handshake was incomplete or invalid, possibly on an earlier connection. This alone does not indicate a bad credential.")
        }
        if result.priorConnection {
            Text("Earlier TCP requests may still be active. Their replies do not count here.")
        }
        if let udp = result.udp {
            Text("\(udp.rawValue) UDP can belong to an earlier session. Confirm receipt in your app.")
        }
        if result.otherTraffic {
            Text("Activity on the other proxy port cannot confirm a reply on \(entry.rawValue).")
        }
        if result.unassignedFailure {
            Text("A local handshake timed out or capacity was reached. Check Activity for details.")
        }
    }
}
