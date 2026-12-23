import Foundation

/// A user-requested comparison of two readings in one running session.
/// A delta can come from any application. Never pair overlapping flows.
enum ActivityCheck: Equatable {
    case waiting, contact, requested, admitted, target, tcp, udp, both, dropped, mixed, unavailable
    case failed(String)

    static func compare(_ initial: Report, _ current: Report) -> Self {
        let baseline = initial.activity.lastSequence ?? 0
        let a = current.activity
        func new(_ event: Event?) -> Bool { (event?.sequence ?? 0) > baseline }
        guard (a.lastSequence ?? 0) >= baseline, current.tcp.requests >= initial.tcp.requests,
            current.udp.received >= initial.udp.received,
            current.udp.deliveredToSocket >= initial.udp.deliveredToSocket
        else { return .unavailable }
        let tcp = new(a.tcpFirstReply)
        let udp = new(a.udpFirstDelivery) || current.udp.deliveredToSocket > initial.udp.deliveredToSocket
        if let failure = [a.localFailed, a.tcpFailed, a.udpFailed].compactMap({ $0 })
            .filter(new).max(by: { $0.sequence < $1.sequence })
        {
            if tcp || udp { return .mixed }
            let help: String?
            if a.localFailed?.sequence == failure.sequence {
                help = current.local.lastFailure?.help
            } else if a.tcpFailed?.sequence == failure.sequence {
                help = current.tcp.lastFailure?.help
            } else {
                help = current.udp.lastFailure?.help
            }
            return .failed(help ?? "Open Activity to review the latest failure.")
        }
        let old = initial.udp
        let next = current.udp
        if next.oversize > old.oversize || next.replyOversize > old.replyOversize
            || next.queueFull > old.queueFull || next.sessionLimit > old.sessionLimit
            || next.sessionClosed > old.sessionClosed
        {
            return tcp || udp ? .mixed : .dropped
        }
        if tcp && udp { return .both }
        if tcp { return .tcp }
        if udp { return .udp }
        if current.udp.targetReplies > initial.udp.targetReplies { return .target }
        if new(a.tcpAdmitted) || new(a.udpAdmitted) { return .admitted }
        if new(a.tcpRequested) || current.udp.received > initial.udp.received { return .requested }
        if new(a.localAccepted) { return .contact }
        return .waiting
    }

    var title: String {
        switch self {
        case .waiting: "Waiting for a new request"
        case .contact: "Local connection only"
        case .requested: "Request received"
        case .admitted: "Request accepted"
        case .target: "UDP reply reached the proxy"
        case .tcp: "New TCP reply sent locally"
        case .udp: "New UDP reply sent locally"
        case .both: "TCP and UDP replies sent locally"
        case .dropped: "UDP datagrams dropped"
        case .mixed: "Replies and failures observed"
        case .failed: "A request failed"
        case .unavailable: "Status unavailable"
        }
    }

    func guidance(finished: Bool) -> String {
        switch self {
        case .waiting where !finished:
            "Open a new connection in your app now. Existing TCP streams may show no new events."
        case .waiting, .contact:
            "Check the app’s proxy type, host and port. Try a fresh connection."
        case .requested, .admitted:
            "No local reply observed yet. Check the result in your app and see Activity."
        case .target:
            "Local delivery is unconfirmed. Look for UDP send errors or oversized replies in Activity."
        case .tcp, .udp, .both:
            "Confirm the result in your app. Another request could have produced this reply."
        case .mixed:
            "Some traffic succeeded. Check the result in your app and review failures in Activity."
        case .dropped: "Check datagram size and local capacity in Activity before trying again."
        case .failed(let help): help
        case .unavailable: "Check the local proxy in Overview before trying again."
        }
    }
}
