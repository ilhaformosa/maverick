import Foundation

/// A final status request covers traffic between the last periodic sample
/// and the deadline. Cancelling or losing coverage yields no final verdict.
struct TrafficCheckWindow {
    enum Phase: Equatable {
        case ready, preparing
        case watching(Int)
        case finishing
        case complete(Int)
        case endedEarly, interrupted

        var running: Bool {
            switch self {
            case .preparing, .watching, .finishing: true
            default: false
            }
        }
    }

    private(set) var phase = Phase.ready
    private(set) var result: ActivityCheck?
    private var initial: Report?
    private var start = ContinuousClock.now
    private var last = ContinuousClock.now

    mutating func begin() {
        initial = nil
        result = nil
        phase = .preparing
    }

    mutating func end(interrupted: Bool) {
        guard phase.running else { return }
        phase = interrupted ? .interrupted : .endedEarly
        initial = nil
        result = nil
    }

    mutating func read(
        _ sample: Report?, for entry: ActivityCheck.Entry, at now: ContinuousClock.Instant = ContinuousClock.now
    ) {
        guard phase.running else { return }
        if phase == .preparing {
            initial = sample
            start = now
        } else if now < last || last.duration(to: now) > .seconds(6) {
            end(interrupted: true)
            return
        }
        guard let sample, let baseline = initial,
            let check = ActivityCheck.compare(baseline, sample, for: entry)
        else {
            end(interrupted: true)
            return
        }
        last = now
        result = check
        let elapsed = start.duration(to: now)
        if phase == .finishing {
            phase = .complete(Int(elapsed.components.seconds))
            initial = nil
        } else if elapsed >= .seconds(45) {
            phase = .finishing
        } else {
            phase = .watching(45 - Int(elapsed.components.seconds))
        }
    }
}
