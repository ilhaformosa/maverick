import Darwin
import Foundation
import XCTest

@testable import MaverickMenu

final class MemoryVault: RevisionStore {
    enum Failure: Error { case denied, locked, missing, duplicate, unacknowledged }
    var failRead: Failure?
    var deniedRead: RevisionVault.Key?
    var denyNextWrite = false
    var loseNextAcknowledgement = false
    var denyRemoval = false
    var entries: [RevisionVault.Key: Data] = [:]

    func insert(_ value: Data, at key: RevisionVault.Key) throws {
        if key.slot == .next && denyNextWrite { throw Failure.denied }
        guard entries[key] == nil else { throw Failure.duplicate }
        entries[key] = value
        if key.slot == .next && loseNextAcknowledgement { throw Failure.unacknowledged }
    }

    func read(_ key: RevisionVault.Key) throws -> Data {
        if let failRead { throw failRead }
        if key == deniedRead { throw Failure.denied }
        guard let data = entries[key] else { throw Failure.missing }
        return data
    }

    func remove(_ key: RevisionVault.Key) throws {
        if denyRemoval { throw Failure.denied }
        entries[key] = nil
    }
}

final class CredentialTests: XCTestCase {
    func testScheduledReadDenialAfterReopenPreservesBothRevisions() throws {
        let store = MemoryVault()
        let current = RevisionVault(store: store)
        let installed = UUID()
        let update = UUID()
        func pair() -> RevisionVault.Pair {
            .init(active: Data(UUID().uuidString.utf8), next: Data(UUID().uuidString.utf8))
        }
        let earlier = pair()
        let later = pair()
        let saved = try current.stage(earlier, for: installed)
        let initial = store.entries
        store.deniedRead = .init(revision: update, slot: .next)
        XCTAssertThrowsError(try current.stage(later, for: update))
        XCTAssertTrue(store.entries == initial)
        store.deniedRead = nil
        let candidate = try current.stage(later, for: update)
        let intact = store.entries
        let replacement = RevisionVault(store: store)
        store.deniedRead = try XCTUnwrap(candidate.next)
        // Access to active material alone cannot authorize a scheduled profile.
        XCTAssertNoThrow(try store.read(candidate.active))
        XCTAssertThrowsError(try replacement.resolve(candidate, for: update, scheduled: true)) {
            XCTAssertEqual($0 as? MemoryVault.Failure, .denied)
        }
        XCTAssertTrue(try current.resolve(saved, for: installed, scheduled: true) == earlier)
        XCTAssertTrue(store.entries == intact)
        store.deniedRead = nil
        XCTAssertTrue(try replacement.resolve(candidate, for: update, scheduled: true) == later)
        XCTAssertTrue(store.entries == intact)
    }

    func testIsolatedRevisionLifecycle() throws {
        let store = MemoryVault()
        let vault = RevisionVault(store: store)
        let first = UUID()
        let second = UUID()
        let old = RevisionVault.Pair(active: Data(UUID().uuidString.utf8), next: nil)
        let replacement = RevisionVault.Pair(
            active: Data(UUID().uuidString.utf8), next: Data(UUID().uuidString.utf8))
        let oldIndex = try vault.stage(old, for: first)
        let committed = try JSONEncoder().encode(oldIndex)
        XCTAssertNil(committed.range(of: old.active))
        XCTAssertNil(committed.range(of: old.active.base64EncodedData()))
        XCTAssertThrowsError(try vault.stage(replacement, for: first))
        store.denyNextWrite = true
        XCTAssertThrowsError(try vault.stage(replacement, for: second))
        XCTAssertEqual(store.entries.count, 1)
        store.denyNextWrite = false
        store.failRead = .locked
        XCTAssertThrowsError(try vault.stage(replacement, for: second))
        XCTAssertEqual(store.entries.count, 1)
        store.failRead = nil
        let candidate = try vault.stage(replacement, for: second)
        let next = try XCTUnwrap(candidate.next)
        let references = try JSONEncoder().encode(candidate)
        for value in [replacement.active, try XCTUnwrap(replacement.next)] {
            XCTAssertNil(references.range(of: value))
            XCTAssertNil(references.range(of: value.base64EncodedData()))
        }
        // Simulate an interrupted index update and an older build reopening
        // the last committed revision. A staged update cannot replace it.
        let prior = try JSONDecoder().decode(RevisionVault.Index.self, from: committed)
        let reopened = RevisionVault(store: store)
        XCTAssertTrue(try reopened.resolve(prior, for: first, scheduled: false) == old)
        for failure in [MemoryVault.Failure.locked, .denied] {
            store.failRead = failure
            XCTAssertThrowsError(try reopened.resolve(candidate, for: second, scheduled: true))
            XCTAssertThrowsError(try reopened.resolve(prior, for: first, scheduled: false))
        }
        store.failRead = nil
        XCTAssertThrowsError(try reopened.resolve(candidate, for: first, scheduled: true))
        XCTAssertThrowsError(try reopened.resolve(candidate, for: second, scheduled: false))
        XCTAssertThrowsError(try reopened.resolve(prior, for: first, scheduled: true))
        let mixed = RevisionVault.Index(active: prior.active, next: next)
        XCTAssertThrowsError(try reopened.resolve(mixed, for: second, scheduled: true))
        let intact = store.entries[next]
        let badValues: [Data?] = [store.entries[candidate.active], store.entries[prior.active], Data(), nil]
        for invalid in badValues {
            store.entries[next] = invalid
            XCTAssertThrowsError(try reopened.resolve(candidate, for: second, scheduled: true))
        }
        store.entries[next] = intact
        XCTAssertTrue(try reopened.resolve(candidate, for: second, scheduled: true) == replacement)
        try store.remove(candidate.active)
        XCTAssertThrowsError(try reopened.resolve(candidate, for: second, scheduled: true))
        try store.remove(next)
        XCTAssertTrue(try reopened.resolve(prior, for: first, scheduled: false) == old)
        XCTAssertEqual(store.entries.count, 1)
    }

    // Demonstrate a one-shot transfer to the existing CLI without putting
    // private bytes in arguments, environment, output or another regular file.
    // The control lease remains a separate pipe. This is not the app's store.
    @MainActor func testOneShotProfilePipeKeepsTheControlLease() async throws {
        let fixture = try LocalFixture()
        let vault = RevisionVault(store: MemoryVault())
        let input = try Data(contentsOf: fixture.yaml)
        let revision = UUID()
        let ref = try vault.stage(.init(active: input, next: nil), for: revision)
        let directory = fixture.folder.appending(path: "handoff")
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        let channel = directory.appending(path: "client.yaml")
        guard mkfifo(channel.path, 0o600) == 0 else { throw LocalIssue.localIO }
        let session = ClientSession(core: fixture.core)
        var listening = false
        var stopped = false
        var ended = false
        var issue: LocalIssue?
        try session.start(in: directory) { event in
            switch event {
            case .listening(let addresses, _): listening = addresses.socks.hasPrefix("127.0.0.1:")
            case .stopped: stopped = true
            }
        } onEnd: { failure in
            ended = true
            issue = failure
        }
        do {
            let deadline = ContinuousClock.now + .seconds(8)
            var fd: Int32 = -1
            while fd == -1 {
                fd = Darwin.open(channel.path, O_WRONLY | O_NONBLOCK)
                if fd == -1 {
                    guard errno == ENXIO, !ended, ContinuousClock.now < deadline else {
                        throw LocalIssue.timeout
                    }
                    try await Task.sleep(for: .milliseconds(10))
                }
            }
            let writer = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
            try writer.prepareForChild()
            try writer.write(contentsOf: vault.resolve(ref, for: revision, scheduled: false).active)
            try writer.close()
            while !listening && !ended {
                guard ContinuousClock.now < deadline else { throw LocalIssue.timeout }
                try await Task.sleep(for: .milliseconds(10))
            }
            XCTAssertTrue(listening)
            XCTAssertFalse(ended)
            let metadata = try FileManager.default.attributesOfItem(atPath: channel.path)
            var info = stat()
            XCTAssertEqual(lstat(channel.path, &info), 0)
            XCTAssertEqual(info.st_mode & S_IFMT, S_IFIFO)
            XCTAssertEqual(metadata[.posixPermissions] as? Int, 0o600)
            try FileManager.default.removeItem(at: channel)
            XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: directory.path).isEmpty)
        } catch {
            await session.stop()
            throw error
        }
        await session.stop()
        XCTAssertNil(issue)
        XCTAssertTrue(stopped && ended)
    }
}
