import Foundation

// This contract belongs to a local parent and its own bundled executable.
// Local addresses and server names must stay out of exported diagnostics.
struct CheckResult: Decodable, Sendable {
    struct Trust: Decodable, Sendable {
        let outerCa, outerPin, originCa, originPin: Bool
        let roots: Roots
    }
    struct CredentialSchedule: Decodable, Sendable {
        let checkedAt: Int64
        let nextAt: Int64?
        let automatic, nextReferenced, usingNext: Bool

        func switchedSinceReview(at date: Date) -> Bool {
            guard automatic, !usingNext, let nextAt, checkedAt < nextAt else { return false }
            return date.timeIntervalSince1970 >= Double(nextAt)
        }
    }
    struct Identity: Decodable, Sendable {
        let credentialSchedule: CredentialSchedule?
        let address, name: String
        let origin: String?
        let serverPin, originPin: String?
        let listeners: Listeners
        let changes: [Change]?
        let bindingRequired: Bool
        let bindingEnabled: Bool?
        let keyExchange: String
        let rootEnvironment: Bool
    }
    let interface: Int
    let ok: Bool
    let version: String
    let compiledH3: Bool
    let check: String
    let reason: String?
    let remote: String
    let systemRoutingChanged: Bool
    let trust: Trust?
    let paths: [PathResult]?
    let configured: Policy?
    let staged: Bool?
    let sessionFrame: Int?
    let `private`: Identity?

    func validate(_ version: String, kind: String) throws {
        guard interface == 1, self.version == version, compiledH3, check == kind,
            remote == "unverified", !systemRoutingChanged
        else {
            throw LocalIssue.incompatible
        }
        guard ok else { throw LocalIssue(rawValue: reason ?? "") ?? .unavailable }
    }
}

struct Preview: Sendable {
    let identity: CheckResult.Identity
    let trust: CheckResult.Trust
    let policy: Policy

    init(_ response: CheckResult, version: String, staged: Bool) throws {
        try response.validate(version, kind: "configuration")
        guard response.staged == staged, let identity = response.private,
            let trust = response.trust, let policy = response.configured,
            !policy.systemRoutingChanged
        else { throw LocalIssue.incompatible }
        guard !identity.rootEnvironment else { throw LocalIssue.incompatible }
        self.identity = identity
        self.trust = trust
        self.policy = policy
    }
}

struct Listeners: Codable, Sendable, Equatable {
    let socks: String
    let http: String?
    let dns: String?

    static func setting(_ value: String?) -> String {
        guard let value else { return "Off" }
        return value.hasSuffix(":0") ? String(value.dropLast(2)) + " (automatic port)" : value
    }

    func changes(from previous: Listeners) -> [String] {
        [
            ("SOCKS5", Optional(previous.socks), Optional(socks)),
            ("HTTP", previous.http, http), ("DNS", previous.dns, dns),
        ].compactMap { name, old, new in
            old == new ? nil : "\(name)  \(Self.setting(old)) → \(Self.setting(new))"
        }
    }

    func changes(since item: Profile?, configured: Ports) -> [String] {
        guard let item, let old = item.lastPorts else { return [] }
        var result: [String]
        if let previous = item.lastListeners {
            result = changes(from: previous)
        } else {
            result = Ports(self).changes(from: old)
            result.append("Earlier hosts are unknown. Check each address.")
        }
        if let previous = item.lastConfiguredPorts {
            let pairs = [
                ("SOCKS5", Optional(previous.socks), Optional(configured.socks)),
                ("HTTP", previous.http, configured.http), ("DNS", previous.dns, configured.dns),
            ]
            for (name, before, after) in pairs {
                if let before, let after, (before == 0) != (after == 0) {
                    result.append("\(name) · \(after == 0 ? "Now automatic" : "Now fixed")")
                }
            }
        }
        return result
    }

    func validate() throws {
        for value in [socks, http, dns].compactMap({ $0 }) {
            guard let i = value.lastIndex(of: ":"),
                let port = UInt16(value[value.index(after: i)...]), port != 0
            else { throw LocalIssue.incompatible }
            let host = value[..<i]
            if host == "[::1]" { continue }
            let octets = host.split(separator: ".", omittingEmptySubsequences: false)
            guard octets.count == 4, octets.first == "127",
                octets.allSatisfy({ UInt8($0) != nil })
            else { throw LocalIssue.listenerScope }
        }
    }
}

enum ClientStatus: Sendable {
    case listening(Listeners, Report)
    case stopped(Report)

    private struct Envelope: Decodable {
        let interface: Int
        let state: String
        let reason: String?
        let listeners: Listeners?
        let report: Report?
    }

    static func read(_ data: Data, version: String) throws -> ClientStatus {
        let record = try JSONDecoder.maverick.decode(Envelope.self, from: data)
        guard record.interface == 1 else { throw LocalIssue.incompatible }
        if record.state == "error" {
            throw LocalIssue(rawValue: record.reason ?? "") ?? .unavailable
        }
        guard let report = record.report, report.version == version, report.schema == 1,
            report.compiledH3, !report.configured.systemRoutingChanged
        else {
            throw LocalIssue.incompatible
        }
        switch record.state {
        case "listening":
            guard let listeners = record.listeners else { throw LocalIssue.incompatible }
            try listeners.validate()
            return .listening(listeners, report)
        case "stopped": return .stopped(report)
        default: throw LocalIssue.incompatible
        }
    }
}

extension JSONDecoder {
    static var maverick: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }
}
