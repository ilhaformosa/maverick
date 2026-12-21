import Darwin
import Foundation
import XCTest

@testable import MaverickMenu

/// A test-only stand-in for a credential service. No Keychain calls,
/// signing identity or user profiles participate.
private struct MemoryVault {
    enum Failure: Error { case denied, missing, save }
    struct Reference: Codable {
        let revision: UUID
    }

    var denyRead = false
    var denyWrite = false
    private(set) var entries: [UUID: Data] = [:]

    mutating func stage(_ bytes: Data) throws -> Reference {
        if denyWrite { throw Failure.denied }
        let reference = Reference(revision: UUID())
        entries[reference.revision] = bytes
        guard try read(reference) == bytes else { throw Failure.save }
        return reference
    }

    func read(_ reference: Reference) throws -> Data {
        if denyRead { throw Failure.denied }
        guard let bytes = entries[reference.revision] else { throw Failure.missing }
        return bytes
    }

    mutating func remove(_ reference: Reference) { entries[reference.revision] = nil }
}

final class CredentialTests: XCTestCase {
    func testIsolatedRevisionLifecycle() throws {
        var vault = MemoryVault()
        let first = Data(UUID().uuidString.utf8)
        let second = Data(UUID().uuidString.utf8)
        let old = try vault.stage(first)
        let index = try JSONEncoder().encode(old)
        XCTAssertNil(index.range(of: first))
        vault.denyWrite = true
        XCTAssertThrowsError(try vault.stage(second))
        vault.denyWrite = false
        let candidate = try vault.stage(second)
        // Simulate a failed metadata update and a fresh installation
        // reading the last committed reference.
        let reopened = try JSONDecoder().decode(MemoryVault.Reference.self, from: index)
        XCTAssertTrue(try vault.read(reopened) == first)
        XCTAssertNotEqual(reopened.revision, candidate.revision)
        vault.denyRead = true
        XCTAssertThrowsError(try vault.read(candidate))
        XCTAssertThrowsError(try vault.read(reopened))
        vault.denyRead = false
        XCTAssertTrue(try vault.read(candidate) == second)
        vault.remove(candidate)
        XCTAssertThrowsError(try vault.read(candidate))
        XCTAssertTrue(try vault.read(old) == first)
        XCTAssertEqual(vault.entries.count, 1)
    }

    // Demonstrate a one-shot transfer to the existing CLI without putting
    // private bytes in arguments, environment, output or another regular file.
    // The control lease remains a separate pipe. This is not the app's store.
    @MainActor func testOneShotProfilePipeKeepsTheControlLease() async throws {
        let fixture = try LocalFixture()
        var vault = MemoryVault()
        let input = try Data(contentsOf: fixture.yaml)
        let ref = try vault.stage(input)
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
            try writer.write(contentsOf: vault.read(ref))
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
