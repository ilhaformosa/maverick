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
    var archived: Bool?
    var retained: Bool?
    var lastPorts: Ports?

    var group: UUID { family ?? id }
    var number: Int { revision ?? 1 }
    var isArchived: Bool { archived == true }
    var isRetained: Bool { retained == true }
}

struct Catalog: Codable, Sendable, Equatable {
    var profiles: [Profile] = []
    var selectedID: Profile.ID?
    var previousID: Profile.ID?

    var selected: Profile? { profiles.first { $0.id == selectedID } }
    var previous: Profile? { profiles.first { $0.id == previousID } }
    var lastSuccessful: Profile? {
        profiles.filter { $0.lastReply != nil }.max {
            ($0.lastReply ?? .distantPast) < ($1.lastReply ?? .distantPast)
        }
    }
    var active: [Profile] { profiles.filter { !$0.isArchived } }

    func revisions(of item: Profile) -> [Profile] {
        profiles.filter { $0.group == item.group }.sorted { $0.number > $1.number }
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
        let visible = active
        guard let from = visible.firstIndex(where: { $0.id == item.id }),
            visible.indices.contains(from + offset),
            let i = profiles.firstIndex(where: { $0.id == item.id }),
            let j = profiles.firstIndex(where: { $0.id == visible[from + offset].id })
        else { return }
        profiles.swapAt(i, j)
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

    var automatic: Bool { socks == 0 || http == 0 || dns == 0 }
}
