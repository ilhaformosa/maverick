import Darwin
import Foundation
import XCTest

@testable import MaverickMenu

// Only the two generated, scheduled profiles used by the loopback peers.
// Their public CA forces the real reviewer to render a relocated JSON
// document. Do not interpret arbitrary YAML or expose a production store.
private struct ReviewedPair {
    typealias Object = [String: Any]
    private var root, server, auth, rotation, next: Object

    init(_ data: Data) throws {
        guard let root = try JSONSerialization.jsonObject(with: data) as? Object,
            let server = root["server"] as? Object,
            server["ca_cert"] as? String == "server.pem",
            let auth = root["auth"] as? Object,
            let rotation = auth["rotation"] as? Object,
            rotation["auto_switch"] as? Bool == true,
            let next = rotation["next"] as? Object
        else { throw LocalIssue.session }
        self.root = root
        self.server = server
        self.auth = auth
        self.rotation = rotation
        self.next = next
    }

    mutating func separate() throws -> RevisionVault.Pair {
        guard let current = server.removeValue(forKey: "secret") as? String,
            let scheduled = next.removeValue(forKey: "secret") as? String, current != scheduled
        else { throw LocalIssue.session }
        return .init(active: Data(current.utf8), next: Data(scheduled.utf8))
    }

    mutating func encoded() throws -> Data {
        root["server"] = server
        rotation["next"] = next
        auth["rotation"] = rotation
        root["auth"] = auth
        return try JSONSerialization.data(withJSONObject: root, options: .sortedKeys)
    }

    mutating func restore(_ pair: RevisionVault.Pair) throws -> SessionDocument {
        guard server["secret"] == nil, next["secret"] == nil, let scheduled = pair.next else {
            throw LocalIssue.session
        }
        server["secret"] = String(decoding: pair.active, as: UTF8.self)
        next["secret"] = String(decoding: scheduled, as: UTF8.self)
        let body = try encoded()
        var frame = Data([0x4D, 0x56, 0x53, 1])
        var length = UInt32(body.count).bigEndian
        withUnsafeBytes(of: &length) { frame.append(contentsOf: $0) }
        frame.append(body)
        return try SessionDocument(frame: frame)
    }
}

private struct TestRevision {
    struct Settings: Codable {
        let revision: UUID
        let document: Data
    }

    let directory: URL
    let id: UUID

    var index: RevisionVault.Index {
        get throws {
            try JSONDecoder().decode(
                RevisionVault.Index.self, from: Data(contentsOf: directory.appending(path: "references.json")))
        }
    }

    func reopen(_ store: MemoryVault) throws -> SessionDocument {
        let metadata = try JSONDecoder().decode(
            Settings.self, from: Data(contentsOf: directory.appending(path: "settings.json")))
        guard metadata.revision == id else { throw LocalIssue.session }
        var config = try ReviewedPair(metadata.document)
        let pair = try RevisionVault(store: store).resolve(index, for: id, scheduled: true)
        return try config.restore(pair)
    }

    func retire(from store: MemoryVault) throws {
        let keys = try index
        guard keys.active == RevisionVault.Key(revision: id, slot: .active),
            let next = keys.next, next == RevisionVault.Key(revision: id, slot: .next)
        else { throw RevisionVault.Failure.inconsistent }
        try store.remove(next)
        try store.remove(keys.active)
    }
}

// The test parent acts as an in-memory store across four independent Swift
// hosts. Only test slots and the launch context travel on inherited stdin.
// Settings, references and the public CA must be read back from the library.
private struct HostState: Codable {
    enum Step: String, Codable { case save, original, update, rollback }
    let folder: URL
    let executable: URL
    let version: String
    var step = Step.save
    var pid = getpid()
    var revisions: [UUID] = []
    var interrupted: UUID?
    var entries: [RevisionVault.Key: Data] = [:]

    // One small message in each direction. Half-close even though the
    // receiver still needs its own end for the return trip.
    private static let limit = 4096

    func send(to socket: FileHandle) throws {
        let bytes = try JSONEncoder().encode(self)
        guard bytes.count <= Self.limit else { throw LocalIssue.session }
        try socket.write(contentsOf: bytes)
        guard shutdown(socket.fileDescriptor, SHUT_WR) == 0 else { throw LocalIssue.session }
    }

    static func receive(from socket: FileHandle) throws -> Self {
        var data = Data()
        while let part = try socket.read(upToCount: limit), !part.isEmpty {
            guard data.count + part.count <= limit else { throw LocalIssue.session }
            data.append(part)
        }
        guard let state = try? JSONDecoder().decode(Self.self, from: data) else { throw LocalIssue.session }
        return state
    }
}

@MainActor
final class CredentialSessionTests: XCTestCase {
    // Capture the actual reviewed frame without changing SessionDocument's
    // access control or writing any additional private client document.
    private func stage(
        _ source: URL, library: ProfileLibrary, store: MemoryVault, revision: UUID = UUID()
    ) async throws -> TestRevision {
        let candidate = try await library.prepare(.yaml(source))
        defer { library.discard(candidate) }
        let schedule = try XCTUnwrap(candidate.preview.identity.credentialSchedule)
        XCTAssertTrue(schedule.automatic)
        XCTAssertEqual(schedule.usingNext, source.lastPathComponent == "update.yaml")
        XCTAssertNotNil(schedule.nextAt)
        let pipe = Pipe()
        let writer = pipe.fileHandleForWriting
        let sending = Task.detached {
            defer { try? writer.close() }
            try candidate.document.send(to: writer)
        }
        let frame = try pipe.fileHandleForReading.readToEnd() ?? Data()
        try await sending.value
        _ = try SessionDocument(frame: frame)
        var config = try ReviewedPair(Data(frame.dropFirst(8)))
        let pair = try config.separate()
        let document = try config.encoded()
        let settings = try JSONEncoder().encode(TestRevision.Settings(revision: revision, document: document))
        let refs = try RevisionVault(store: store).stage(pair, for: revision)
        let directory = library.root.appending(path: revision.uuidString)
        do {
            let index = try JSONEncoder().encode(refs)
            for secret in [pair.active, try XCTUnwrap(pair.next)] {
                for data in [document, settings, index] {
                    guard data.range(of: secret) == nil, data.range(of: secret.base64EncodedData()) == nil else {
                        throw LocalIssue.preservation
                    }
                }
            }
            try writePrivate(settings, to: candidate.checked.appending(path: "settings.json"))
            try writePrivate(index, to: candidate.checked.appending(path: "references.json"))
            try FileManager.default.moveItem(at: candidate.checked, to: directory)
        } catch {
            if let next = refs.next { try store.remove(next) }
            try store.remove(refs.active)
            throw error
        }
        return TestRevision(directory: directory, id: revision)
    }

    private func wait(seconds: Int = 12, until ready: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(seconds)
        while !ready() {
            guard ContinuousClock.now < deadline else { throw LocalIssue.timeout }
            try await Task.sleep(for: .milliseconds(15))
        }
    }

    private func exchange(
        _ phase: String, revision: TestRevision, store: MemoryVault, core: CoreProgram, folder: URL
    ) async throws {
        let files = try FileManager.default.contentsOfDirectory(atPath: revision.directory.path)
        XCTAssertEqual(files.sorted(), ["references.json", "server.pem", "settings.json"])
        let session = ClientSession(core: core)
        var port: UInt16?
        var initial: Report?
        var final: Report?
        var ended = false
        var problem: LocalIssue?
        // Resolve both slots before spawning the private client. It reads no
        // client.yaml. Its ordinary Rust parser and startup checks still run.
        try session.start(in: revision.directory, document: revision.reopen(store)) { event in
            switch event {
            case .listening(let listeners, let report):
                if initial == nil { initial = report }
                port = Ports(listeners).socks
            case .stopped(let report): final = report
            }
        } onEnd: { issue in
            problem = issue
            ended = true
        }
        do {
            try await wait { ended || port != nil }
            guard !ended, let port, port != 0 else { throw problem ?? LocalIssue.session }
            let passed = folder.appending(path: phase + ".passed")
            try Data(String(port).utf8).write(to: folder.appending(path: phase + ".port"), options: .atomic)
            try await wait { ended || FileManager.default.fileExists(atPath: passed.path) }
            guard !ended, FileManager.default.fileExists(atPath: passed.path) else { throw LocalIssue.session }
        } catch {
            await session.stop()
            throw error
        }
        await session.stop()
        guard ended, problem == nil, let initial, let final, final.activity.tcpFirstReply != nil,
            final.activity.udpFirstDelivery != nil
        else { throw problem ?? LocalIssue.interrupted }
        let socks = try XCTUnwrap(ActivityCheck.compare(initial, final, for: .socks))
        let http = try XCTUnwrap(ActivityCheck.compare(initial, final, for: .http))
        XCTAssertEqual(socks.tcp, .replied)
        XCTAssertEqual(socks.udp, .sent)
        XCTAssertEqual(http.tcp, .waiting)
        XCTAssertTrue(http.otherTraffic)
        XCTAssertNil(http.udp)
    }

    private func relaunch(_ request: HostState) async throws -> HostState {
        let bundle = Bundle(for: CredentialSessionTests.self).bundleURL
        let runner = URL(fileURLWithPath: CommandLine.arguments[0])
        guard runner.lastPathComponent == "xctest", bundle.pathExtension == "xctest" else {
            throw LocalIssue.incompatible
        }
        let channel = try ReviewChannel()
        let host = Process()
        host.executableURL = runner
        host.currentDirectoryURL = request.folder
        let test = "MaverickMenuTests.CredentialSessionTests/testReopenedCredentialsAndRollbackOverPrivateSession"
        host.arguments = ["-XCTest", test, bundle.path]
        // Exclude the driver, any inherited test selection and the parent’s
        // output location. A worker can never start another group of tests.
        var environment = [
            "LC_ALL": "C", "TMPDIR": request.folder.path, "MAVERICK_REVISION_WORKER": String(getpid()),
        ]
        for key in ["DEVELOPER_DIR", "DYLD_FRAMEWORK_PATH", "DYLD_LIBRARY_PATH"] {
            environment[key] = ProcessInfo.processInfo.environment[key]
        }
        host.environment = environment
        host.standardInput = channel.child
        host.standardOutput = FileHandle.nullDevice
        host.standardError = FileHandle.nullDevice
        try host.run()
        let pid = host.processIdentifier
        defer {
            host.stopUnresponsiveHelper()
            host.waitUntilExit()
            try? channel.parent.close()
        }
        try channel.child.close()
        try request.send(to: channel.parent)
        // Give the worker time to close its own client on an interrupted exchange.
        try await wait(seconds: 25) { !host.isRunning }
        guard !host.isRunning, host.terminationReason == .exit, host.terminationStatus == 0 else {
            throw LocalIssue.interrupted
        }
        let reply = try HostState.receive(from: channel.parent)
        guard reply.pid == pid, reply.step == request.step else { throw LocalIssue.session }
        return reply
    }

    private func runWorker() async throws {
        let socket = FileHandle.standardInput
        try socket.prepareForChild()
        var state = try HostState.receive(from: socket)
        guard state.pid == getppid() else { throw LocalIssue.session }
        let folder = state.folder
        let core = CoreProgram(executable: state.executable, version: state.version)
        let library = ProfileLibrary(root: folder.appending(path: "Review"), core: core)
        let store = MemoryVault()
        store.entries = state.entries
        let revisions = state.revisions.map {
            TestRevision(directory: library.root.appending(path: $0.uuidString), id: $0)
        }
        switch state.step {
        case .save:
            let first = try await stage(folder.appending(path: "original.yaml"), library: library, store: store)
            state.revisions.append(first.id)

            // Both test-store values can be confirmed before the revision
            // index can be installed. Force a real destination conflict.
            // The next process must still use the original pair.
            let occupied = UUID()
            let directory = library.root.appending(path: occupied.uuidString)
            try FileManager.default.createDirectory(
                at: directory, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
            let marker = directory.appending(path: "existing")
            let sentinel = Data("preserve".utf8)
            try writePrivate(sentinel, to: marker)
            let previous = store.entries
            do {
                _ = try await stage(
                    folder.appending(path: "update.yaml"), library: library, store: store, revision: occupied)
                XCTFail("An occupied destination was replaced")
            } catch CocoaError.fileWriteFileExists {}
            XCTAssertTrue(store.entries == previous)
            XCTAssertTrue(try Data(contentsOf: marker) == sentinel)
            _ = try first.reopen(store)
        case .original:
            let first = try XCTUnwrap(revisions.first)
            try await exchange("original", revision: first, store: store, core: core, folder: folder)
            let update = folder.appending(path: "update.yaml")
            store.denyNextWrite = true
            do {
                _ = try await stage(update, library: library, store: store)
                XCTFail("A partial save was accepted")
            } catch MemoryVault.Failure.denied {}
            XCTAssertEqual(store.entries.count, 2)
            store.denyNextWrite = false

            // Both writes take effect, the second acknowledgement is lost,
            // and rollback cannot remove the first. The failed revision must
            // never become selectable. Its test-only owner survives this host.
            let interrupted = UUID()
            state.interrupted = interrupted
            store.loseNextAcknowledgement = true
            store.denyRemoval = true
            do {
                _ = try await stage(update, library: library, store: store, revision: interrupted)
                XCTFail("An unconfirmed write was published")
            } catch MemoryVault.Failure.denied {}
            store.loseNextAcknowledgement = false
            store.denyRemoval = false
            XCTAssertEqual(store.entries.count, 4)
            XCTAssertFalse(FileManager.default.fileExists(atPath: library.root.appending(path: interrupted.uuidString).path))
            _ = try first.reopen(store)
            let second = try await stage(update, library: library, store: store)
            XCTAssertEqual(store.entries.count, 6)
            state.revisions.append(second.id)
        case .update:
            let first = try XCTUnwrap(revisions.first)
            let second = try XCTUnwrap(revisions.last)
            // Only the two known synthetic keys created by the failed
            // attempt are eligible. Compare to the reviewed replacement
            // before the test owner authorizes cleanup.
            let id = try XCTUnwrap(state.interrupted)
            guard !state.revisions.contains(id) else { throw LocalIssue.preservation }
            let abandoned = RevisionVault.Index(
                active: .init(revision: id, slot: .active), next: .init(revision: id, slot: .next))
            let vault = RevisionVault(store: store)
            let pending = try vault.resolve(abandoned, for: id, scheduled: true)
            let committed = try vault.resolve(second.index, for: second.id, scheduled: true)
            guard pending == committed else { throw LocalIssue.preservation }
            try store.remove(XCTUnwrap(abandoned.next))
            try store.remove(abandoned.active)
            state.interrupted = nil
            XCTAssertEqual(store.entries.count, 4)
            _ = try first.reopen(store)
            try verifyRefusals(first, second, store: store)
            try await exchange("update", revision: second, store: store, core: core, folder: folder)
            try second.retire(from: store)
            state.revisions.removeLast()
        case .rollback:
            let first = try XCTUnwrap(revisions.first)
            try await exchange("rollback", revision: first, store: store, core: core, folder: folder)
            try first.retire(from: store)
            state.revisions.removeLast()
            XCTAssertTrue(store.entries.isEmpty)
        }
        state.entries = store.entries
        state.pid = getpid()
        try state.send(to: socket)
    }

    private func verifyRefusals(_ first: TestRevision, _ second: TestRevision, store: MemoryVault) throws {
        let file = second.directory.appending(path: "settings.json")
        let originalSettings = try Data(contentsOf: file)
        try Data(contentsOf: first.directory.appending(path: "settings.json")).write(to: file)
        do {
            _ = try second.reopen(store)
            XCTFail("Settings from a different revision were accepted")
        } catch LocalIssue.session {}
        try originalSettings.write(to: file)
        let references = second.directory.appending(path: "references.json")
        let savedReferences = try Data(contentsOf: references)
        let priorEntries = store.entries
        try JSONEncoder().encode(first.index).write(to: references)
        XCTAssertThrowsError(try second.retire(from: store))
        XCTAssertTrue(store.entries == priorEntries)
        try savedReferences.write(to: references)
        store.failRead = .denied
        do {
            _ = try second.reopen(store)
            XCTFail("Denied credentials were opened")
        } catch MemoryVault.Failure.denied {}
        store.failRead = nil
        let next = try XCTUnwrap(second.index.next)
        // Exercise selective denial in the reopened host. The active slot
        // still works, but only the complete earlier revision may be used.
        store.deniedRead = next
        _ = try store.read(second.index.active)
        do {
            _ = try second.reopen(store)
            XCTFail("A partial revision was opened")
        } catch MemoryVault.Failure.denied {}
        _ = try first.reopen(store)
        XCTAssertTrue(store.entries == priorEntries)
        XCTAssertTrue(try Data(contentsOf: file) == originalSettings)
        XCTAssertTrue(try Data(contentsOf: references) == savedReferences)
        store.deniedRead = nil
        _ = try second.reopen(store)

        let saved = try XCTUnwrap(store.entries.removeValue(forKey: next))
        do {
            _ = try second.reopen(store)
            XCTFail("Missing scheduled material was accepted")
        } catch MemoryVault.Failure.missing {}
        store.entries[next] = saved
    }

    func testReopenedCredentialsAndRollbackOverPrivateSession() async throws {
        let env = ProcessInfo.processInfo.environment
        if let role = env["MAVERICK_REVISION_WORKER"] {
            guard Int32(role) == getppid(), env["MAVERICK_REVISION_DRIVER"] == nil else {
                throw LocalIssue.session
            }
            try await runWorker()
            return
        }
        guard let driver = env["MAVERICK_REVISION_DRIVER"] else {
            throw XCTSkip("Run the Mac checks with the isolated revision peer")
        }
        let core = try CoreProgram(
            executable: URL(fileURLWithPath: XCTUnwrap(env["MAVERICK_TEST_CORE"])),
            version: XCTUnwrap(env["MAVERICK_TEST_VERSION"]))
        let home = URL(fileURLWithPath: try XCTUnwrap(env["MAVERICK_TEST_HOME"]))
        let folder = home.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        let files = FileManager.default
        try files.createDirectory(
            at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer {
            do { try files.removeItem(at: folder) }
            catch { XCTFail("Failed to remove the synthetic revision test folder") }
        }
        let peer = Process()
        peer.executableURL = URL(fileURLWithPath: driver)
        peer.currentDirectoryURL = folder
        peer.arguments = ["--ignored", "--exact", "credential_session::revision_peer"]
        peer.environment = ["LC_ALL": "C", "TMPDIR": folder.path, "MAVERICK_REVISION_PEER": "1"]
        peer.standardInput = FileHandle.nullDevice
        peer.standardOutput = FileHandle.nullDevice
        peer.standardError = FileHandle.nullDevice
        try peer.run()
        defer {
            peer.stopUnresponsiveHelper()
            peer.waitUntilExit()
        }
        let ready = folder.appending(path: "ready")
        try await wait { !peer.isRunning || files.fileExists(atPath: ready.path) }
        guard peer.isRunning, files.fileExists(atPath: ready.path) else { throw LocalIssue.unavailable }
        let original = folder.appending(path: "original.yaml")
        let update = folder.appending(path: "update.yaml")
        let originalBytes = try Data(contentsOf: original)
        let replacementBytes = try Data(contentsOf: update)
        var state = HostState(folder: folder, executable: core.executable, version: core.version)
        var hosts: Set<Int32> = [getpid()]
        let steps: [(HostState.Step, Int)] = [(.save, 1), (.original, 2), (.update, 1), (.rollback, 0)]
        for (step, count) in steps {
            print("Mac revision host: \(step.rawValue)")
            state.step = step
            state.pid = getpid()
            guard peer.isRunning else { throw LocalIssue.interrupted }
            let reply = try await relaunch(state)
            guard hosts.insert(reply.pid).inserted, reply.revisions.count == count,
                (reply.interrupted != nil) == (step == .original),
                reply.entries.count == 2 * count + (step == .original ? 2 : 0)
            else { throw LocalIssue.session }
            // The original revision survives the update and its retirement.
            if count > 0, let first = state.revisions.first {
                guard reply.revisions.first == first else { throw LocalIssue.session }
                for (key, value) in state.entries where key.revision == first {
                    guard reply.entries[key] == value else { throw LocalIssue.session }
                }
            }
            state = reply
        }
        try await wait { !peer.isRunning }
        guard peer.terminationReason == .exit, peer.terminationStatus == 0 else {
            throw LocalIssue.interrupted
        }
        XCTAssertTrue(try Data(contentsOf: original) == originalBytes)
        XCTAssertTrue(try Data(contentsOf: update) == replacementBytes)
        try await checkRecoveredFiles(originalBytes, core: core, folder: folder)
        try writePrivate(Data("passed\n".utf8), to: home.appending(path: "revision.result"))
    }

    // Reuse the peer's synthetic two-slot profile and public CA after it
    // exits. Only the isolated recovery copy is modified.
    private func checkRecoveredFiles(_ original: Data, core: CoreProgram, folder: URL) async throws {
        let library = ProfileLibrary(root: folder.appending(path: "Recovery"), core: core)
        let directory = library.root.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let file = directory.appending(path: "client.yaml")
        try writePrivate(original, to: file)
        let model = ClientModel(library: library)
        model.repair(fromBackup: false)
        let copy = try XCTUnwrap(model.recovery.first)
        model.inspect(copy)
        try await wait { !model.busy }
        XCTAssertEqual(model.issue, .outerCA)
        XCTAssertNil(model.recoveryPreview)

        let ca = directory.appending(path: "ca.pem")
        let certificate = try Data(contentsOf: folder.appending(path: "ca.pem"))
        try writePrivate(certificate, to: ca)
        for removeScheduled in [false, true] {
            typealias Object = [String: Any]
            var body = try XCTUnwrap(JSONSerialization.jsonObject(with: original) as? Object)
            if removeScheduled {
                var auth = try XCTUnwrap(body["auth"] as? Object)
                var rotation = try XCTUnwrap(auth["rotation"] as? Object)
                var next = try XCTUnwrap(rotation["next"] as? Object)
                next["secret"] = nil
                rotation["next"] = next
                auth["rotation"] = rotation
                body["auth"] = auth
            } else {
                var server = try XCTUnwrap(body["server"] as? Object)
                server["secret"] = nil
                body["server"] = server
            }
            let incomplete = try JSONSerialization.data(withJSONObject: body)
            try incomplete.write(to: file)
            model.inspect(copy)
            try await wait { !model.busy }
            // Earlier helpers can only identify a configuration error.
            XCTAssertTrue(model.issue == .credential || model.issue == .config)
            XCTAssertNil(model.recoveryPreview)
            XCTAssertTrue(try Data(contentsOf: file) == incomplete)
        }

        try original.write(to: file)
        model.inspect(copy)
        try await wait { !model.busy }
        XCTAssertTrue(model.recoveryPreview?.trust.outerCa == true)
        // A different, still valid PEM must invalidate the earlier review.
        let changed = certificate + Data("\n".utf8)
        try changed.write(to: ca)
        model.register(name: "Changed CA")
        try await wait { !model.busy }
        XCTAssertEqual(model.issue, .recoveryChanged)
        XCTAssertNil(model.recoveryPreview)
        XCTAssertTrue(try library.load().profiles.isEmpty)
        XCTAssertTrue(try Data(contentsOf: ca) == changed)

        try certificate.write(to: ca)
        model.inspect(copy)
        try await wait { !model.busy }
        model.register(name: "Restored")
        try await wait { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertEqual(model.catalog.profiles.map(\.id), [copy.id])
        XCTAssertNil(model.catalog.selected)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertNil(model.report)
        // The helper relocates ca.pem to server.pem in its private stage.
        // Registration keeps the earlier layout and its original bytes.
        XCTAssertTrue(try Data(contentsOf: file) == original)
        XCTAssertTrue(try Data(contentsOf: ca) == certificate)

        // The same relative CA path points at a different valid PEM
        // after moving an interrupted save. Keep the original unlisted.
        let id = UUID()
        let pending = library.root.appending(path: ".review-" + id.uuidString)
        let checked = pending.appending(path: "checked")
        try FileManager.default.createDirectory(
            at: checked, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        try writePrivate(certificate, to: pending.appending(path: "issuer.pem"))
        try writePrivate(changed, to: library.root.appending(path: "issuer.pem"))
        var relative = try XCTUnwrap(JSONSerialization.jsonObject(with: original) as? [String: Any])
        var server = try XCTUnwrap(relative["server"] as? [String: Any])
        server["ca_cert"] = "../issuer.pem"
        relative["server"] = server
        let relativeBytes = try JSONSerialization.data(withJSONObject: relative)
        try writePrivate(relativeBytes, to: checked.appending(path: "client.yaml"))
        model.discover()
        let interrupted = try XCTUnwrap(model.recovery.first { $0.id == id })
        model.inspect(interrupted)
        try await wait { !model.busy }
        XCTAssertTrue(model.recoveryPreview?.trust.outerCa == true)
        model.register(name: "Moved")
        try await wait { !model.busy }
        XCTAssertEqual(model.issue, .recoveryChanged)
        XCTAssertTrue(try Data(contentsOf: interrupted.file) == relativeBytes)
        XCTAssertEqual(try library.load().profiles.map(\.id), [copy.id])
    }
}
