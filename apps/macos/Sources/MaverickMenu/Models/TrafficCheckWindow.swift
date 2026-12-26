import Foundation

/// A final status request covers traffic between the last periodic sample
/// and the deadline. Cancelling or losing coverage yields no final verdict.
struct TrafficCheckWindow {
    enum Interruption: String {
        case user = "Ended early at your request."
        case guideClosed = "Ended early when the guide closed."
        case sleep = "Interrupted when the Mac went to sleep."
        case status = "Status interrupted. Try again after a fresh reading."
    }

    enum Phase: Equatable {
        case ready, preparing
        case watching(Int)
        case finishing
        case complete(Int)
        case incomplete(Interruption)

        var running: Bool {
            switch self {
            case .preparing, .watching, .finishing: true
            default: false
            }
        }
    }

    private(set) var phase = Phase.ready
    private(set) var entry: ActivityCheck.Entry?
    private(set) var activeID: UUID?
    private(set) var endedAt: Date?
    private(set) var result: ActivityCheck?
    private var initial: Report?
    private var start = ContinuousClock.now
    private var last = ContinuousClock.now

    mutating func begin(for entry: ActivityCheck.Entry) {
        guard !phase.running else { return }
        self = Self()
        self.entry = entry
        activeID = UUID()
        phase = .preparing
    }

    mutating func end(_ reason: Interruption) {
        guard phase.running else { return }
        result = nil
        finish(.incomplete(reason))
    }

    private mutating func finish(_ outcome: Phase) {
        phase = outcome
        activeID = nil
        initial = nil
        endedAt = .now
    }

    mutating func read(_ sample: Report?, at now: ContinuousClock.Instant = ContinuousClock.now) {
        guard phase.running, let entry else { return }
        if phase == .preparing {
            initial = sample
            start = now
        } else if now < last || last.duration(to: now) > .seconds(6) {
            end(.status)
            return
        }
        guard let sample, let baseline = initial,
            let check = ActivityCheck.compare(baseline, sample, for: entry)
        else {
            end(.status)
            return
        }
        last = now
        result = check
        let elapsed = start.duration(to: now)
        if phase == .finishing {
            finish(.complete(Int(elapsed.components.seconds)))
        } else if elapsed >= .seconds(45) {
            phase = .finishing
        } else {
            phase = .watching(45 - Int(elapsed.components.seconds))
        }
    }
}
