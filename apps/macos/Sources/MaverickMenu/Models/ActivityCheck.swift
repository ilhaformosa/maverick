import Foundation

/// Compare two readings in the same run. Only TCP has request-scoped evidence.
/// UDP counters still include associations opened before the check.
struct ActivityCheck: Equatable {
    enum Entry: String {
        case socks = "SOCKS5"
        case http = "HTTP CONNECT"

        func tcp(_ local: LocalStats) -> ListenerTCP? { self == .http ? local.httpTcp : local.socksTcp }
        func accepts(_ local: LocalStats) -> UInt64 { self == .http ? local.httpAccepted : local.socksAccepted }
        func handshakeIssues(_ local: LocalStats) -> UInt64 { self == .http ? local.httpInvalid : local.socksInvalid }

        func needsHandshakeCheck(_ local: LocalStats) -> Bool {
            tcp(local)?.handshakeRecoveryPending ?? (handshakeIssues(local) > 0)
        }
    }

    enum TCP: Equatable {
        case waiting, contact, requested, admitted, replied, interrupted, mixed, unknown
        case failed(OpenIssue?)
        case localWriteError, noReply, partialReply
        case idle(replied: Bool), cancelled(replied: Bool)

        func title(finished: Bool) -> String {
            switch self {
            case .waiting: finished ? "No new TCP request observed" : "Waiting for a new TCP request"
            case .contact: "Local connection · no new TCP request"
            case .requested: "New TCP request received"
            case .admitted: "New TCP request accepted"
            case .replied: "Local reply on a new TCP request"
            case .interrupted: "A new TCP transfer was interrupted"
            case .mixed: "Replies and failures observed"
            case .failed: "A new TCP request failed"
            case .localWriteError: "Accepted remotely · local confirmation failed"
            case .noReply: "Connection ended without a reply"
            case .partialReply: "Reply observed before the transfer was interrupted"
            case .idle(let replied): replied ? "Idle timeout after a reply" : "Idle timeout without a reply"
            case .cancelled(let replied): replied ? "Cancelled after a reply" : "Cancelled without a reply"
            case .unknown: "TCP request details unavailable for this listener"
            }
        }

        func guidance(finished: Bool, stateKnown: Bool = false) -> String {
            switch self {
            case .waiting where !finished: "Switch to your app now and open a new connection."
            case .waiting, .contact:
                "Check the app’s proxy type, host and port. Try a fresh connection."
            case .requested where stateKnown && finished:
                "The request was still opening when the check ended. See Activity for the latest result."
            case .admitted where stateKnown && finished:
                "No reply had arrived when the check ended. Check your app and Activity for the latest result."
            case .requested where stateKnown: "Opening the connection. Check Activity for the result."
            case .admitted where stateKnown: "Waiting for a local reply. Check the request in your app."
            case .requested, .admitted:
                "This core cannot confirm whether the request has ended. Check your app and try a fresh connection."
            case .localWriteError:
                "The proxy could not send the connection confirmation to your app. Check the app and open a fresh connection."
            case .noReply, .idle(replied: false), .cancelled(replied: false):
                "This connection has ended. Check the destination and open a fresh connection."
            case .partialReply, .idle(replied: true), .cancelled(replied: true):
                "This connection has ended. Check your app for incomplete data before trying again."
            case .replied: "Confirm the result in your app. Another app can use this same listener."
            case .interrupted: "Check the result in your app and review TCP endings in Activity."
            case .mixed: "Confirm the result in your app. Check this listener’s counts in Activity."
            case .failed(let reason): reason?.help ?? "Check this listener’s counts in Activity."
            case .unknown: "The core reports combined traffic. A reply cannot confirm the selected listener."
            }
        }
    }

    enum UDP: String {
        case received = "SOCKS5 UDP traffic observed."
        case admitted = "A SOCKS5 UDP session was accepted."
        case target = "A UDP reply reached the proxy. Local delivery is unconfirmed."
        case sent = "A UDP reply was sent locally."
        case dropped = "UDP drops or failures observed. Check Activity."
        case mixed = "UDP replies and failures observed. Check Activity."
    }

    let tcp: TCP
    let requestNumber: UInt64?
    let writeErrorRequest: UInt64?
    let mixedOpenFailure: OpenIssue?
    let sawInterruption: Bool
    let udp: UDP?
    let priorConnection: Bool
    let sawHandshakeIssue: Bool
    let otherTraffic: Bool
    let unassignedFailure: Bool

    static func compare(_ initial: Report, _ current: Report, for entry: Entry) -> Self? {
        let old = initial.local
        let next = current.local
        let baseline = initial.activity.lastSequence ?? 0
        guard (current.activity.lastSequence ?? 0) >= baseline, current.tcp.requests >= initial.tcp.requests,
            current.udp.received >= initial.udp.received,
            current.udp.deliveredToSocket >= initial.udp.deliveredToSocket,
            entry.accepts(next) >= entry.accepts(old), entry.handshakeIssues(next) >= entry.handshakeIssues(old)
        else { return nil }

        let tcp: TCP
        var mixedOpenFailure: OpenIssue?
        var interrupted = false
        var prior = false
        var requestNumber: UInt64?
        var writeErrorRequest: UInt64?
        if let before = entry.tcp(old), let after = entry.tcp(next) {
            guard after.follows(before) else { return nil }
            // Compare with the request count at the start, never with the last reply.
            let replied =
                after.newestRepliedRequest > before.requests && after.flowsWithReply > before.flowsWithReply
            let failed = after.newestFailedRequest > before.requests && after.openFailures > before.openFailures
            interrupted = (after.newestInterruptedRequest ?? 0) > before.requests
            prior = before.activeRelays > 0 || before.requests > before.admitted + before.openFailures
            if let number = after.newestLocalWriteErrorRequest, number > before.requests {
                writeErrorRequest = number
            }
            if after.requests > before.requests, let latest = after.latestResult {
                tcp = latest
                requestNumber = after.requests
                if failed && after.newestFailedRequest != after.requests { mixedOpenFailure = after.newestFailureReason }
            } else if replied {
                tcp = failed || interrupted ? .mixed : .replied
                if failed { mixedOpenFailure = after.newestFailureReason }
            } else if failed {
                tcp = .failed(after.newestFailureReason)
            } else if interrupted {
                tcp = .interrupted
            } else if after.newestAdmittedRequest > before.requests {
                tcp = .admitted
            } else if after.requests > before.requests {
                tcp = .requested
            } else {
                tcp = entry.accepts(next) > entry.accepts(old) ? .contact : .waiting
            }
        } else {
            tcp = .unknown
        }

        let other: Entry = entry == .socks ? .http : .socks
        let udp = datagrams(initial, current)
        return Self(
            tcp: tcp, requestNumber: requestNumber, writeErrorRequest: writeErrorRequest,
            mixedOpenFailure: mixedOpenFailure, sawInterruption: interrupted,
            udp: entry == .socks ? udp : nil, priorConnection: prior,
            // An incomplete handshake has no request number. A socket accepted
            // before the first reading can close during the check.
            sawHandshakeIssue: entry.handshakeIssues(next) > entry.handshakeIssues(old),
            otherTraffic: other.accepts(next) > other.accepts(old)
                || other.handshakeIssues(next) > other.handshakeIssues(old)
                || other.tcp(next) != other.tcp(old) || (entry == .http && udp != nil),
            unassignedFailure: next.handshakeTimeouts > old.handshakeTimeouts || next.capacity > old.capacity)
    }

    private static func datagrams(_ initial: Report, _ current: Report) -> UDP? {
        let old = initial.udp
        let next = current.udp
        let sent = next.deliveredToSocket > old.deliveredToSocket
        let failed =
            next.openFailures > old.openFailures || next.oversize > old.oversize
            || next.replyOversize > old.replyOversize || next.queueFull > old.queueFull
            || next.sessionLimit > old.sessionLimit || next.sessionClosed > old.sessionClosed
            || current.local.udpInvalid > initial.local.udpInvalid
            || current.local.udpSendErrors > initial.local.udpSendErrors
            || current.local.udpReceiveErrors > initial.local.udpReceiveErrors
        if failed { return sent ? .mixed : .dropped }
        if sent { return .sent }
        if next.targetReplies > old.targetReplies { return .target }
        if (current.activity.udpAdmitted?.sequence ?? 0) > (initial.activity.lastSequence ?? 0) {
            return .admitted
        }
        return next.received > old.received ? .received : nil
    }
}

extension ListenerTCP {
    var latestResult: ActivityCheck.TCP? {
        guard requests > 0, let latestRequestState else { return nil }
        let replied = newestRepliedRequest == requests
        switch latestRequestState {
        case .opening: return .requested
        case .admitted: return .admitted
        case .replied: return .replied
        case .openFailed: return .failed(newestFailureReason)
        case .localWriteError: return .localWriteError
        case .graceful: return replied ? .replied : .noReply
        case .idleTimeout: return .idle(replied: replied)
        case .reset, .interrupted: return replied ? .partialReply : .interrupted
        case .cancelled: return .cancelled(replied: replied)
        }
    }
}
