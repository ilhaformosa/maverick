import Foundation

// Extensions are optional so a 1.0 index remains readable without migration.
struct Profile: Codable, Identifiable, Sendable, Equatable {
    enum Source: String, Codable, Sendable {
        case yaml, portable
        var label: String {
            switch self {
            case .yaml: "Private YAML"
            case .portable: "Portable link"
            }
        }
    }
    let id: UUID
    var name: String
    let source: Source
    let imported: Date
    var family: UUID?
    var revision: Int?
    var lastStarted: Date?
    var lastReply: Date?
    var lastTCPReply: Date?
    var lastUDPDelivery: Date?
    var archived: Bool?
    var retained: Bool?
    var lastPorts: Ports?
    var trial: Bool?
    var preferred: Bool?
    var recovered: Bool?
    var localPorts: Ports?
    var lastListeners: Listeners?
    var lastConfiguredPorts: Ports?

    var isTrial: Bool { trial == true }

    var shortName: String {
        // Keep the distinguishing suffix in menus and selection notices.
        name.count > 30 ? String(name.prefix(20)) + "…" + name.suffix(9) : name
    }

    var revisionLabel: String {
        if isTrial { return "Trial revision \(number)" }
        if preferred == true { return "Preferred revision \(number)" }
        return "Revision \(number)"
    }

    var lastLocalReply: Date? { [lastTCPReply, lastUDPDelivery].compactMap { $0 }.max() }
    var replyDescription: String {
        if let reply = lastLocalReply { return "Local reply · \(reply.formatted())" }
        if let lastReply { return "Earlier record · \(lastReply.formatted()) · Delivery unknown" }
        return "No local reply recorded"
    }

    var sidebarLabel: String {
        if isTrial || preferred == true { return revisionLabel }
        if recovered == true { return "Recovered copy" }
        if isRetained { return "Bookmarked" }
        return number > 1 ? "Revision \(number)" : source.label
    }

    var selectionWarning: String {
        "“\(name)” · \(revisionLabel). Confirm this copy is still authorized. Never use revoked or exposed credentials. The proxy stays stopped."
    }

    var group: UUID { family ?? id }
    var number: Int { revision ?? 1 }
    var isArchived: Bool { archived == true }
    var isRetained: Bool { retained == true }
}

struct Catalog: Codable, Sendable, Equatable {
    var profiles: [Profile] = []
    var selectedID: Profile.ID?
    var previousID: Profile.ID?
    // Only an explicit move records an order. Older catalogs use insertion order.
    var familyOrder: [UUID]?

    var selected: Profile? { profiles.first { $0.id == selectedID } }
    var previous: Profile? { profiles.first { $0.id == previousID } }
    var lastSuccessful: Profile? {
        profiles.filter { $0.lastLocalReply != nil }.max {
            ($0.lastLocalReply ?? .distantPast) < ($1.lastLocalReply ?? .distantPast)
        }
    }
    var active: [Profile] { profiles.filter { !$0.isArchived } }

    // An archived revision still holds its family's place in the library.
    private var orderedFamilies: [UUID] {
        var seen = Set<UUID>()
        return ((familyOrder ?? []) + profiles.map(\.group)).filter { seen.insert($0).inserted }
    }

    // A trial is visible while selected. Leaving it returns this row to
    // the preferred revision, without changing the selection or starting it.
    var sidebar: [Profile] {
        let families = Dictionary(grouping: active, by: \.group)
        return orderedFamilies.compactMap { group in
            guard let family = families[group] else { return nil }
            return family.first(where: { $0.id == selectedID })
                ?? family.first(where: { $0.preferred == true })
                ?? family.filter { !$0.isTrial }.max(by: { $0.number < $1.number })
                ?? family.max(by: { $0.number < $1.number })
        }
    }

    var orderedRevisions: [Profile] {
        let available = Dictionary(grouping: active, by: \.group)
        return sidebar.flatMap { (available[$0.group] ?? []).sorted { $0.number > $1.number } }
    }

    func needsReview(_ profile: Profile) -> Bool {
        profile.recovered == true || profile.isTrial
            || profiles.contains { $0.group == profile.group && $0.number > profile.number }
    }

    // A timestamp from another run is history, not evidence for this decision.
    mutating func prefer(_ profile: Profile, verifiedRevision: UUID?) throws {
        guard selectedID == profile.id, let selected, !selected.isArchived,
            verifiedRevision == selected.id, selected.lastLocalReply != nil
        else { throw LocalIssue.confirmation }
        for index in profiles.indices where profiles[index].group == selected.group {
            let current = profiles[index].id == selected.id
            profiles[index].preferred = current ? true : nil
            if current { profiles[index].trial = nil }
        }
    }

    func revisions(of item: Profile) -> [Profile] {
        profiles.filter { $0.group == item.group }.sorted { $0.number > $1.number }
    }

    // A first trial can have an earlier copy without any explicit preference.
    func alternative(to item: Profile) -> Profile? {
        let saved = revisions(of: item).filter { $0.id != item.id && !$0.isArchived && !$0.isTrial }
        return saved.first { $0.preferred == true } ?? saved.first
    }

    func lastStart(in item: Profile) -> Profile? {
        profiles.filter { $0.group == item.group && $0.lastPorts != nil }.max {
            ($0.lastStarted ?? .distantPast) < ($1.lastStarted ?? .distantPast)
        }
    }

    func nextName(for item: Profile) -> String {
        let stem = String((profiles.first { $0.id == item.group }?.name ?? item.name).prefix(48))
        return availableName(stem + " · ", starting: (revisions(of: item).first?.number ?? 0) + 1)
    }

    var suggestedName: String { availableName("Profile ", starting: profiles.count + 1) }

    private func availableName(_ stem: String, starting: Int) -> String {
        var number = starting
        while profiles.contains(where: {
            $0.name.localizedCaseInsensitiveCompare(stem + String(number)) == .orderedSame
        }) { number += 1 }
        return stem + String(number)
    }

    func checkedName(_ raw: String, except id: UUID? = nil) throws -> String {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...60).contains(name.count),
            !name.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
        else { throw LocalIssue.invalidName }
        guard
            !profiles.contains(where: {
                $0.id != id && $0.name.localizedCaseInsensitiveCompare(name) == .orderedSame
            })
        else { throw LocalIssue.duplicateName }
        return name
    }

    mutating func select(_ id: Profile.ID?) throws {
        guard id != selectedID else { return }
        guard id == nil || active.contains(where: { $0.id == id }) else { throw LocalIssue.library }
        if let selectedID { previousID = selectedID }
        if previousID == id { previousID = nil }
        selectedID = id
    }

    mutating func change(_ id: UUID, _ edit: (inout Profile) -> Void) throws {
        guard let index = profiles.firstIndex(where: { $0.id == id }) else { throw LocalIssue.library }
        edit(&profiles[index])
        if profiles[index].isArchived && id == selectedID { try select(nil) }
    }

    mutating func move(_ item: Profile, by offset: Int) {
        var order = orderedFamilies
        let available = Set(active.map(\.group))
        let visible = order.indices.filter { available.contains(order[$0]) }
        guard !item.isArchived, let from = visible.firstIndex(where: { order[$0] == item.group }),
            visible.indices.contains(from + offset)
        else { return }
        order.swapAt(visible[from], visible[from + offset])
        familyOrder = order
    }
}

struct Ports: Codable, Sendable, Equatable {
    let socks: UInt16
    let http: UInt16?
    let dns: UInt16?

    init(socks: UInt16, http: UInt16?, dns: UInt16?) {
        self.socks = socks
        self.http = http
        self.dns = dns
    }

    init(_ addresses: Listeners) {
        func read(_ address: String) -> UInt16? { UInt16(address.split(separator: ":").last ?? "") }
        self.init(
            socks: read(addresses.socks) ?? 0, http: addresses.http.flatMap(read),
            dns: addresses.dns.flatMap(read))
    }

    func changes(from previous: Ports) -> [String] {
        func label(_ port: UInt16?) -> String { port == 0 ? "Automatic" : (port.map(String.init) ?? "Off") }
        return [
            ("SOCKS5", Optional(previous.socks), Optional(socks)),
            ("HTTP", previous.http, http), ("DNS", previous.dns, dns),
        ].compactMap { name, old, new in
            old == new ? nil : "\(name)  \(label(old)) → \(label(new))"
        }
    }

    var automatic: Bool { socks == 0 || http == 0 || dns == 0 }
}
