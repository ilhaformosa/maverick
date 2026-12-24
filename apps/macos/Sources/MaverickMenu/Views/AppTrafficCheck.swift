import AppKit
import Combine
import SwiftUI

struct AppTrafficCheck: View {
    let client: ClientModel
    let entry: ActivityCheck.Entry
    let reveal: () -> Void
    @State private var window = TrafficCheckWindow()

    private var status: String {
        switch window.phase {
        case .ready: "Check for traffic"
        case .preparing: "Reading local status…"
        case .watching(let remaining): "\(remaining)s remaining"
        case .finishing: "Reading final status…"
        case .complete(let elapsed): "Check complete · \(elapsed)s including final read"
        case .endedEarly: "Ended early. Start again for a full check."
        case .interrupted: "Check interrupted. Start again after a fresh status reading."
        }
    }

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("\(entry.rawValue) · \(status)").font(.headline)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if window.phase.running {
                        Button("End Check") { window.end(interrupted: false) }
                    } else {
                        Button(window.phase == .ready ? "Start 45s Check" : "Check Again") {
                            window.begin()
                            reveal()
                        }.buttonStyle(.borderedProminent).disabled(client.availableListeners == nil)
                    }
                }
                if let result = window.result, client.availableListeners != nil {
                    Text(result.tcp.title(finished: !window.phase.running)).fontWeight(.medium)
                    if result.udp != nil && (result.tcp == .waiting || result.tcp == .contact) {
                        Text("For a TCP check, open a fresh connection. Confirm UDP replies in your app.")
                    } else {
                        Text(result.tcp.guidance(finished: !window.phase.running))
                    }
                    if let reason = result.mixedOpenFailure {
                        Text("\(entry.rawValue) open failure · \(reason.help)")
                    }
                    if result.sawInterruption, result.tcp != .interrupted {
                        Text("A new \(entry.rawValue) transfer was reset or interrupted. Check the result in your app.")
                    }
                    if result.priorConnection {
                        Text("Earlier TCP connections may still be active. Their replies do not count here.")
                    }
                    if let udp = result.udp {
                        Text("\(udp.rawValue) UDP activity can come from an earlier session.")
                    }
                    if result.otherTraffic {
                        Text("Other listener activity was observed separately.")
                    }
                    if result.unassignedFailure {
                        Text("A local handshake timed out or capacity was reached. The listener is unknown.")
                    }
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
            window.end(interrupted: true)
        }
        .onChange(of: client.statusOverdue) { _, overdue in
            if overdue { window.end(interrupted: true) }
        }
        .task(id: window.phase.running) {
            while window.phase.running && !Task.isCancelled {
                let sample: Report?
                if window.phase == .preparing || window.phase == .finishing {
                    sample = await client.readingForCheck()
                } else {
                    do { try await Task.sleep(for: .seconds(1)) } catch { return }
                    sample = client.availableListeners == nil ? nil : client.latest?.report
                }
                guard !Task.isCancelled else { return }
                window.read(sample, for: entry)
            }
        }
    }
}
