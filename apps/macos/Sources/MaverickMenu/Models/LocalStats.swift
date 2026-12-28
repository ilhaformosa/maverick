import Foundation

enum AutomaticTCPPath: String, Codable, Sendable {
    case pool = "h3_pool"
    case connect = "h3_connect"
    case reuse = "h3_reuse"
    case replacement = "h3_replacement"
    case fallback = "h2_fallback"
    case cooldown = "h2_cooldown"

    var title: String {
        switch self {
        case .pool: "H3 connection pool"
        case .connect: "New H3 connection"
        case .reuse: "Existing H3 connection"
        case .replacement: "H3 replacement after silent reuse"
        case .fallback: "H2 after H3 was unavailable"
        case .cooldown: "H2 during the H3 cooldown"
        }
    }
}

/// Ordinals start at 1 within a listener and reset with each client run.
/// The highest request number for an outcome survives out-of-order completions.
struct ListenerTCP: Codable, Equatable, Sendable {
    let requests, admitted, flowsWithReply, openFailures, activeRelays: UInt64
    let newestAdmittedRequest, newestRepliedRequest, newestFailedRequest: UInt64
    let newestFailureReason: OpenIssue?
    let newestAdmittedPath, newestFailurePath: AutomaticTCPPath?
    let newestInterruptedRequest: UInt64?
    let unresolvedFailureRequest: UInt64?
    let relayEnds: TCPRelayEnds?
    // Only the most recently numbered request on this listener. A late
    // event from an older relay cannot supply the outcome of this one.
    enum RequestState: String, Codable, Sendable {
        case opening, admitted, replied, graceful, reset, interrupted, cancelled
        case openFailed = "open_failed"
        case localWriteError = "local_write_error"
        case idleTimeout = "idle_timeout"
    }
    let latestRequestState: RequestState?
    let newestLocalWriteErrorRequest: UInt64?
    let handshakeRecoveryPending: Bool?

    // An older core could accept a destination without ever starting
    // the relay if the local success response failed. A prior reply
    // cannot account for a missing relay, even in reverse completion order.
    func hasUnconfirmedAdmission(admittedAfterReply: Bool, totalReplies: UInt64) -> Bool {
        guard newestLocalWriteErrorRequest == nil, admitted > flowsWithReply else { return false }
        guard let ends = relayEnds else {
            // With multiple replies, the session's last reply can be for a
            // different request or listener than the highest replied number.
            let replyMayBeEarlier = admittedAfterReply || totalReplies > 1
            return newestAdmittedRequest > newestRepliedRequest
                || (replyMayBeEarlier && activeRelays < admitted)
        }
        var remaining = admitted
        for count in [activeRelays, ends.graceful, ends.reset, ends.interrupted, ends.idleTimeouts, ends.cancelled] {
            guard count <= remaining else { return true }
            remaining -= count
        }
        return remaining > 0
    }

    func follows(_ old: Self) -> Bool {
        let interrupted = newestInterruptedRequest ?? 0
        guard interrupted >= (old.newestInterruptedRequest ?? 0), interrupted <= newestAdmittedRequest else {
            return false
        }
        let writeError = newestLocalWriteErrorRequest ?? 0
        guard writeError >= (old.newestLocalWriteErrorRequest ?? 0), writeError <= newestAdmittedRequest else {
            return false
        }
        return requests >= old.requests && admitted >= old.admitted && openFailures >= old.openFailures
            && flowsWithReply >= old.flowsWithReply && admitted <= requests && openFailures <= requests - admitted
            && flowsWithReply <= admitted && activeRelays <= admitted
            && newestAdmittedRequest >= old.newestAdmittedRequest && newestAdmittedRequest <= requests
            && newestRepliedRequest >= old.newestRepliedRequest && newestRepliedRequest <= newestAdmittedRequest
            && newestFailedRequest >= old.newestFailedRequest && newestFailedRequest <= requests
    }
}

struct LocalStats: Codable, Equatable, Sendable {
    // Older cores report aggregate TCP observations only.
    let socksTcp, httpTcp: ListenerTCP?
    let socksAccepted, httpAccepted, socksInvalid, httpInvalid, handshakeTimeouts, capacity: UInt64
    let udpInvalid, udpReceiveErrors, udpSendErrors, dnsRequests, dnsReplies, dnsFailures: UInt64
    let lastFailure: Refusal?

    enum Refusal: String, Codable, Sendable {
        case socks = "socks_request"
        case http = "http_request"
        case timeout = "handshake_timeout"
        case capacity
        case datagram = "udp_request"
        case receive = "udp_receive"
        case send = "udp_send"
        case dns = "dns_relay"

        var title: String {
            switch self {
            case .socks: "Incomplete or invalid SOCKS5 handshake"
            case .http: "Incomplete or invalid HTTP CONNECT handshake"
            case .timeout: "Local handshake timed out"
            case .capacity: "Local connection limit reached"
            case .datagram: "Invalid SOCKS5 datagram"
            case .receive: "Local UDP read failed"
            case .send: "Local UDP delivery failed"
            case .dns: "DNS relay failed"
            }
        }

        var help: String {
            switch self {
            case .socks: "An app may have closed the connection early. Check its SOCKS5 port and choose no local login."
            case .http: "An app may have closed the connection early. Check its HTTP port and CONNECT support."
            case .timeout: "An app connected but did not finish the local handshake. Check its proxy type and port."
            case .capacity: "Close unused sessions and try the request again."
            case .datagram: "Use an app that supports SOCKS5 UDP ASSOCIATE."
            case .receive, .send: "Check that your app still has its UDP session open and retry."
            case .dns: "Check the DNS relay and ask the operator to verify the configured resolver."
            }
        }
    }
}
