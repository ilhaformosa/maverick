import Foundation

// Only fixed enums and numeric observations are eligible for manual export.
// Do not round-trip the entire private envelope, arbitrary keys or log text.
enum Carrier: String, Codable, Sendable {
    case auto, h2, h3, websocket
    case reliable = "h2_reliable"
    case native = "h3_native"
    var title: String {
        switch self {
        case .auto: "Automatic"
        case .h2: "H2"
        case .h3: "H3"
        case .websocket: "WebSocket"
        case .reliable: "H2 reliable"
        case .native: "H3 native"
        }
    }
}

enum DatagramPolicy: String, Codable, Sendable {
    case none
    case legacy = "h2_legacy"
    case reliable = "h2_reliable"
    case native = "h3_native"
    case automatic = "h3_native,h2_reliable"
    var title: String {
        switch self {
        case .none: "Unavailable"
        case .legacy: "H2 request and reply"
        case .reliable: "H2 reliable"
        case .native: "H3 native"
        case .automatic: "Prefer H3, allow H2"
        }
    }
}

enum Intermediary: String, Codable, Sendable {
    case none, protected, terminating
    var title: String {
        switch self {
        case .none: "Direct"
        case .protected: "Intermediary with inner TLS"
        case .terminating: "Intermediary can read tunnel contents"
        }
    }
}

struct Policy: Codable, Sendable, Equatable {
    enum ApplicationDNS: String, Codable, Sendable { case unverified }
    let applicationDnsPath: ApplicationDNS
    let tcpPreference: Carrier
    let intermediary: Intermediary
    let udpAllowed: DatagramPolicy
    let localDnsRelay: Bool
    let clientShaping: Bool
    let systemRoutingChanged: Bool
}

struct Event: Codable, Sendable {
    let sequence: UInt64
    let ageMs: UInt64

    func date(at sample: Date) -> Date { sample.addingTimeInterval(-Double(ageMs) / 1000) }

    func follows(_ other: Event?) -> Bool {
        sequence > (other?.sequence ?? 0)
    }
}

struct Activity: Codable, Sendable {
    let localAccepted, localFailed, dnsReply: Event?
    let tcpRequested, tcpAdmitted, tcpFailed, tcpFirstReply, tcpIdleTimeout: Event?
    let tcpReset, tcpInterrupted: Event?
    let udpAdmitted, udpFailed, udpFirstReply, udpFirstDelivery: Event?
    let h3Unavailable, h3CooldownSkip, h3UdpUnsupported: Event?

    var latestRelayFailure: Event? {
        guard let tcpReset else { return tcpInterrupted }
        return tcpReset.follows(tcpInterrupted) ? tcpReset : tcpInterrupted
    }

    // Event sequence is monotonic within one client session. Ages also
    // change on idle polls and should never trigger a window relayout.
    var lastSequence: UInt64? {
        [
            localAccepted, localFailed, dnsReply,
            tcpRequested, tcpAdmitted, tcpFailed, tcpFirstReply, tcpIdleTimeout, tcpReset, tcpInterrupted,
            udpAdmitted, udpFailed, udpFirstReply, udpFirstDelivery,
            h3Unavailable, h3CooldownSkip, h3UdpUnsupported,
        ]
        .compactMap { $0?.sequence }.max()
    }
}

struct TCPRelayEnds: Codable, Sendable, Equatable {
    let graceful, reset, interrupted, idleTimeouts, cancelled: UInt64
    // Subset of reset and interrupted with a reply on that exact relay.
    let failuresAfterReply: UInt64
}

struct TCPStats: Codable, Sendable, Equatable {
    let requests: UInt64
    let activeRelays, h2Admitted, h3Admitted, websocketAdmitted: UInt64
    let flowsWithReply, idleTimeouts, openFailures: UInt64
    let relayEnds: TCPRelayEnds?
    let lastAdmittedCarrier: Carrier?
    let lastSetupMs: UInt64?
    let lastFailure: OpenIssue?
}

struct UDPStats: Codable, Sendable, Equatable {
    let h2LegacyAdmitted, h2ReliableAdmitted, h3NativeAdmitted: UInt64
    let received, queued, targetReplies, deliveredToSocket: UInt64
    let openFailures, oversize, queueFull, sessionLimit, sessionClosed, replyOversize: UInt64
    let ingressQueueFull, sessionQueueFull: UInt64
    // Earlier cores only separated input refusals from session refusals.
    let ingressBytesFull, ingressSlotsFull: UInt64?
    let lastFirstReplyMs: UInt64?
    let lastSessionCarrier: Carrier?
    let lastFailure: OpenIssue?

    var lastRoute: String? {
        lastSessionCarrier?.title ?? (h2LegacyAdmitted > 0 ? "H2 request and reply" : nil)
    }
}

struct DatagramStats: Codable, Sendable, Equatable {
    let finishedTraffic: Bool
    let datagramsSent, datagramsReceived, datagramsLost, datagramsEvicted, datagramsUnread: UInt64
    let inboundDatagramDrops, outboundDatagramDrops: UInt64
}

struct Pool: Codable, Sendable, Equatable {
    let connectionsCreated, streamsReused, idleReplacements, singleStreamPeers: UInt64
}

struct Choices: Codable, Sendable, Equatable {
    let h3Unavailable, h3CooldownSkips, h3UdpUnsupported: UInt64
}

struct Report: Codable, Sendable {
    let schema: Int
    let version: String
    let compiledH3: Bool
    let configured: Policy
    let activity: Activity
    let local: LocalStats
    let tcp: TCPStats
    let udp: UDPStats
    let h3Datagrams: DatagramStats?
    let h3Pool: Pool
    let automaticSelection: Choices

    var latestReply: Event? {
        // A target reply and a nonzero delivery total can belong to different
        // associations. Older reports lack evidence of the local send time.
        [activity.tcpFirstReply, activity.udpFirstDelivery].compactMap { $0 }.max { $0.sequence < $1.sequence }
    }

    func sameActivity(as previous: Self) -> Bool {
        activity.lastSequence == previous.activity.lastSequence
            && local == previous.local && tcp == previous.tcp && udp == previous.udp
            && h3Datagrams == previous.h3Datagrams
            && h3Pool == previous.h3Pool && automaticSelection == previous.automaticSelection
            && configured == previous.configured
    }

    func summary(version expected: String, final: Bool) throws -> Data {
        struct Export: Encodable {
            let menuSchema = 1
            let finalSample: Bool
            let report: Report
        }
        guard schema == 1, version == expected, !configured.systemRoutingChanged else {
            throw LocalIssue.incompatible
        }
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        encoder.outputFormatting = [.sortedKeys, .prettyPrinted]
        return try encoder.encode(Export(finalSample: final, report: self))
    }
}
