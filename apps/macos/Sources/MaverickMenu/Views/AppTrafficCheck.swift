import SwiftUI

struct AppTrafficCheck: View {
    let client: ClientModel
    @State private var run: Date?
    @State private var result: ActivityCheck?
    @State private var remaining = 0

    private var title: String {
        if run == nil && result == .waiting { return "No new request observed" }
        return result?.title ?? (run == nil ? "Check for traffic" : "Reading local status…")
    }

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(title)
                        .font(.headline).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if run != nil {
                        Button("End Check") { run = nil }
                    } else {
                        Button(result == nil ? "Start 45s Check" : "Check Again") {
                            result = nil
                            remaining = 45
                            run = .now
                        }.buttonStyle(.borderedProminent)
                    }
                }
                if let result {
                    Text(result.guidance(finished: run == nil))
                    Text(run == nil ? "Check ended" : "\(remaining)s remaining")
                        .font(.caption).monospacedDigit().foregroundStyle(.secondary)
                }
                Text(
                    "Watches local activity only. No test traffic is sent. Requests from all apps are combined. App identity and DNS choices remain unknown."
                )
                .font(.callout).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true).padding(6)
        }
        .task(id: run) {
            guard run != nil else { return }
            // Take a new reading before inviting a request. Opening the sheet
            // or switching proxy type never initiates a check.
            let previous = client.sample
            client.refresh()
            for _ in 0..<24 {
                if client.sample != previous { break }
                do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
            }
            guard !Task.isCancelled else { return }
            guard client.sample != previous, let initial = client.report else {
                result = .unavailable
                run = nil
                return
            }
            let clock = ContinuousClock()
            let deadline = clock.now + .seconds(45)
            result = .waiting
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(1)) } catch { return }
                guard !Task.isCancelled else { return }
                guard client.phase == .running, let summary = client.summary(at: .now), !summary.stale else {
                    result = .unavailable
                    break
                }
                let left = clock.now.duration(to: deadline)
                remaining = max(0, Int(left.components.seconds) + (left > .zero ? 1 : 0))
                if left < .seconds(-1) { break }
                result = ActivityCheck.compare(initial, summary.report)
                if left <= .zero || result == .unavailable { break }
            }
            run = nil
        }
    }
}
