import Foundation

struct LinkRequirements: Equatable, Sendable {
    let outer, origin: Bool
}

// A file takes precedence over pasted text until it is cleared. Selecting
// the same path again can supply different bytes and a different credential.
struct PortableSelection {
    var file: URL? { didSet { recheck() } }
    var text = "" { didSet { if oldValue != text { recheck() } } }
    var credential: URL?
    var issuer: URL?
    var origin: URL?
    private(set) var revision = UUID()
    private(set) var requirements: LinkRequirements?
    private var checked: Data?

    var sourceTitle: String? {
        if file != nil { return "Selected file" }
        return text.isEmpty ? nil : "Pasted link"
    }

    // Changing the revision asks the import sheet for one fresh local check.
    mutating func recheck() {
        revision = UUID()
        requirements = nil
        checked = nil
        credential = nil
        issuer = nil
        origin = nil
    }

    mutating func accept(_ data: Data, needs: LinkRequirements, for revision: UUID) {
        guard revision == self.revision else { return }
        requirements = needs
        checked = data
    }

    var source: ImportSource? {
        guard let checked, let requirements, let credential,
            !requirements.outer || issuer != nil,
            !requirements.origin || origin != nil
        else { return nil }
        return .link(checked, credential: credential, issuer: issuer, origin: origin)
    }
}

struct PortableResult: Decodable, Sendable {
    let interface: Int
    let version: String
    let ok, paired, written: Bool
    let remote: String
    let outerCa, originCa: Bool?
    let reason: String?
}

enum Roots: String, Decodable, Sendable {
    case webpki
    case defaults = "default_paths"
    case only = "custom_only"
    case additive = "paths_and_custom"
    case mixed = "auto_mixed"

    var label: String {
        switch self {
        case .webpki: "Built-in WebPKI roots"
        case .defaults: "TLS library defaults"
        case .only: "Supplied CA file only"
        case .additive: "Supplied CA and TLS defaults"
        case .mixed: "H3 uses only the supplied CA. H2 also trusts the defaults."
        }
    }
}

enum Change: String, Decodable, Sendable {
    case address, tunnel, origin, credential, transport, listeners, intermediary, settings, authentication
    case name = "certificate_name"
    case outerCA = "server_ca"
    case outerPin = "server_pin"
    case originCA = "origin_ca"
    case originPin = "origin_pin"
    case roots = "root_policy"
    case keyExchange = "key_exchange"

    var label: String {
        switch self {
        case .address: "Connection address"
        case .name: "Certificate name"
        case .tunnel: "Tunnel path"
        case .origin: "Protected origin"
        case .outerCA: "Server CA file"
        case .outerPin: "Server certificate pin"
        case .originCA: "Origin CA file"
        case .originPin: "Origin certificate pin"
        case .roots: "Trusted issuers"
        case .credential: "Credential"
        case .transport: "Transport policy"
        case .listeners: "Local addresses or ports"
        case .intermediary: "Intermediary protection"
        case .keyExchange: "Key exchange requirements"
        case .settings: "Advanced or logging settings"
        case .authentication: "Authentication or credential schedule"
        }
    }
}

struct PathResult: Decodable, Equatable, Sendable {
    enum Step: String, Decodable, Sendable {
        case login = "login_rejected"
        case tcp = "socks_tcp"
        case session = "sdk_udp"
        case udp = "socks_udp"
        case http = "http_connect"
        case dns, shutdown

        var title: String {
            switch self {
            case .login: "Server rejected wrong credentials"
            case .tcp: "SOCKS5 TCP reply"
            case .session: "Independent UDP replies"
            case .udp: "SOCKS5 UDP reply"
            case .http: "HTTP CONNECT reply"
            case .dns: "Local DNS relay"
            case .shutdown: "Local ports released"
            }
        }
    }

    let route: Carrier
    let path: Step
    let ok: Bool

    static func complete(_ results: [Self]) -> Bool {
        let expected = [Carrier.h2, .h3, .auto].flatMap { route in
            let steps: [Step] =
                [.login, .tcp, .session, .udp, .http] + (route == .h2 ? [.dns] : []) + [.shutdown]
            return steps.map { Self(route: route, path: $0, ok: true) }
        }
        return results == expected
    }
}

extension Preview {
    var exchange: String { identity.keyExchange == "require_hybrid" ? "Hybrid required" : "Hybrid preferred" }
    var binding: String {
        if identity.bindingEnabled == false { return "Disabled" }
        if identity.bindingRequired { return "Required" }
        return identity.bindingEnabled == true ? "Optional" : "Unknown"
    }
    var transportDescription: String { "\(policy.tcpPreference.title) · \(policy.udpAllowed.title)" }

    func protectionWarning(from prior: Preview) -> String? {
        var warnings: [String] = []
        if prior.trust.outerPin && !trust.outerPin {
            warnings.append("The server will no longer have to present the pinned certificate.")
        }
        if prior.policy.intermediary == .protected && policy.intermediary != .protected {
            warnings.append("The separate inner connection to the origin was removed.")
        }
        if prior.policy.intermediary != .terminating && policy.intermediary == .terminating {
            warnings.append("The intermediary can read tunnel contents.")
        }
        if prior.trust.roots == .only && trust.roots != .only {
            warnings.append("Trust is no longer limited to the supplied CA.")
        }
        if prior.identity.bindingEnabled == true && identity.bindingEnabled == false {
            warnings.append("Channel binding was disabled.")
        } else if prior.identity.bindingRequired && !identity.bindingRequired {
            warnings.append("Channel binding is no longer required.")
        }
        if prior.identity.keyExchange == "require_hybrid" && identity.keyExchange != "require_hybrid" {
            warnings.append("Hybrid key exchange is now optional.")
        }
        if prior.policy.udpAllowed == .native && [.automatic, .reliable, .legacy].contains(policy.udpAllowed) {
            warnings.append("UDP can now travel over a reliable stream.")
        }
        guard !warnings.isEmpty else { return nil }
        return warnings.joined(separator: " ") + " Confirm with your operator before continuing."
    }
}
