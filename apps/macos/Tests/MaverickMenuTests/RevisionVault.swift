import Foundation

// Test-only contract shared by the in-memory checks and the separately
// built Keychain probe. Nothing in the application links either store.
protocol RevisionStore {
    func insert(_ value: Data, at key: RevisionVault.Key) throws
    func read(_ key: RevisionVault.Key) throws -> Data
    func remove(_ key: RevisionVault.Key) throws
}

struct RevisionVault {
    enum Slot: String, Codable { case active, next }
    struct Key: Codable, Hashable {
        let revision: UUID
        let slot: Slot
    }
    struct Index: Codable {
        let active: Key
        let next: Key?
    }
    struct Pair: Equatable {
        let active: Data
        let next: Data?
    }
    private struct Item: Codable {
        let key: Key
        let value: Data
    }
    enum Failure: Error { case inconsistent }

    let store: any RevisionStore

    // A new revision is publishable only after both items read back exactly.
    // A failed insert gives us no ownership of the existing item.
    func stage(_ pair: Pair, for revision: UUID) throws -> Index {
        let index = Index(
            active: Key(revision: revision, slot: .active),
            next: pair.next.map { _ in Key(revision: revision, slot: .next) })
        var inserted = [Key]()
        func insert(_ bytes: Data, at key: Key) throws {
            try store.insert(JSONEncoder().encode(Item(key: key, value: bytes)), at: key)
            inserted.append(key)
        }
        do {
            try insert(pair.active, at: index.active)
            if let value = pair.next, let key = index.next { try insert(value, at: key) }
            guard try resolve(index, for: revision, scheduled: pair.next != nil) == pair else {
                throw Failure.inconsistent
            }
            return index
        } catch {
            for key in inserted.reversed() { try store.remove(key) }
            throw error
        }
    }

    // Caller supplies the expected revision and rotation policy independently
    // of the references. A missing or corrupt next item blocks the whole open.
    func resolve(_ index: Index, for revision: UUID, scheduled: Bool) throws -> Pair {
        guard index.active == Key(revision: revision, slot: .active),
            index.next == (scheduled ? Key(revision: revision, slot: .next) : nil)
        else { throw Failure.inconsistent }
        func value(_ key: Key) throws -> Data {
            let entry = try JSONDecoder().decode(Item.self, from: store.read(key))
            guard entry.key == key, !entry.value.isEmpty else { throw Failure.inconsistent }
            return entry.value
        }
        return try Pair(active: value(index.active), next: index.next.map(value))
    }
}
