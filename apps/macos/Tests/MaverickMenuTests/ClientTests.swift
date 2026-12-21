import AppKit
import CoreImage
import Darwin
import Foundation
import XCTest

@testable import MaverickMenu

private final class LocalFixture {
    let folder: URL
    let core: CoreProgram
    let library: ProfileLibrary
    let yaml: URL

    init() throws {
        let env = ProcessInfo.processInfo.environment
        guard let binary = env["MAVERICK_TEST_CORE"], let version = env["MAVERICK_TEST_VERSION"] else {
            throw XCTSkip("Run with the bundled full CLI for integration checks")
        }
        let temp =
            env["MAVERICK_TEST_HOME"].map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
        folder = temp.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        core = CoreProgram(executable: URL(fileURLWithPath: binary), version: version)
        library = ProfileLibrary(root: folder.appending(path: "Profiles"), core: core)
        yaml = folder.appending(path: "client.generated.yaml")
        try run(["gen-config", "--h2"])
        try run([
            "config-uri", "export", "--portable", "--client", yaml.lastPathComponent,
            "--credential-file", "credential", "--output", "link",
        ])
        try run([
            "config-uri", "export", "--portable", "--client", yaml.lastPathComponent,
            "--qr", "--credential-file", "qr.credential", "--output", "qr.txt",
        ])
        // These tests never send any application traffic. Use only local
        // listeners with OS-assigned ports, including the passive endpoint.
        let port = try freePort()
        let text = try String(contentsOf: yaml, encoding: .utf8)
            .replacingOccurrences(of: "example.com:443", with: "127.0.0.1:\(port)")
            .replacingOccurrences(of: "example.com", with: "localhost")
            .replacingOccurrences(of: "127.0.0.1:1080", with: "127.0.0.1:0")
            .replacingOccurrences(of: "127.0.0.1:18080", with: "127.0.0.1:0")
            .replacingOccurrences(
                of: "http_connect:\n    enabled: false", with: "http_connect:\n    enabled: true")
        try text.write(to: yaml, atomically: false, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: yaml.path)
    }

    deinit { try? FileManager.default.removeItem(at: folder) }

    private func run(_ args: [String]) throws {
        let process = try core.process(args, directory: folder)
        process.standardOutput = FileHandle.nullDevice
        process.standardInput = FileHandle.nullDevice
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw LocalIssue.unavailable }
    }

    func portable() throws -> ImportSource {
        .link(
            try Data(contentsOf: folder.appending(path: "link")),
            credential: folder.appending(path: "credential"), issuer: nil, origin: nil)
    }
}

private func freePort(_ requested: UInt16 = 0) throws -> UInt16 {
    let fd = socket(AF_INET, SOCK_STREAM, 0)
    guard fd >= 0 else { throw LocalIssue.localIO }
    defer { Darwin.close(fd) }
    return try reserveLocalPort(fd, port: requested)
}

private func reserveLocalPort(_ fd: Int32, port requested: UInt16 = 0) throws -> UInt16 {
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_port = requested.bigEndian
    address.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
    var size = socklen_t(address.sin_len)
    let result = withUnsafeMutablePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            Darwin.bind(fd, $0, size) == 0 && getsockname(fd, $0, &size) == 0
        }
    }
    guard result else { throw LocalIssue.addressInUse }
    return UInt16(bigEndian: address.sin_port)
}

@MainActor
final class ClientTests: XCTestCase {
    private func until(_ condition: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(12)
        while !condition() {
            guard ContinuousClock.now < deadline else { throw LocalIssue.timeout }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    func testLocalPortableQRMatchesItsCredential() async throws {
        let fixture = try LocalFixture()
        let text = fixture.folder.appending(path: "qr.txt")
        let data = try await PortableInput.read(text)
        let image = try PortableInput.terminalQR(String(contentsOf: text, encoding: .utf8))
        let png = fixture.folder.appending(path: "code.png")
        try CIContext().writePNGRepresentation(
            of: image, to: png, format: .RGBA8, colorSpace: CGColorSpaceCreateDeviceRGB())
        let decoded = try await PortableInput.read(png)
        XCTAssertTrue(data == decoded)
        let candidate = try await fixture.library.prepare(
            .link(
                data,
                credential: fixture.folder.appending(path: "qr.credential"), issuer: nil, origin: nil))
        XCTAssertEqual(candidate.preview.policy.tcpPreference, .h2)
        fixture.library.discard(candidate)
        do {
            _ = try await fixture.library.prepare(
                .link(data, credential: fixture.folder.appending(path: "credential"), issuer: nil, origin: nil))
            XCTFail("Mixed link and credential accepted")
        } catch {
            XCTAssertEqual(error as? LocalIssue, .portable)
        }
        XCTAssertTrue(try fixture.library.load().profiles.isEmpty)
    }

    func testPracticeAndImportRestoration() async throws {
        let fixture = try LocalFixture()
        try await fixture.core.practice()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertNil(model.catalog.selected)
        XCTAssertEqual(model.candidate?.preview.identity.name, "localhost")
        XCTAssertTrue(model.save(name: "Home"))
        let original = try XCTUnwrap(model.catalog.selected)
        let index = fixture.library.root.appending(path: "profiles.json")
        let permissions =
            try FileManager.default.attributesOfItem(atPath: index.path)[.posixPermissions] as? Int
        XCTAssertEqual(permissions, 0o600)
        let file = fixture.library.client(for: original)
        let saved = try Data(contentsOf: file)
        model.prepare(try fixture.portable())
        try await until { !model.busy }
        XCTAssertEqual(model.candidate?.source, .portable)
        XCTAssertFalse(model.save(name: "home"))
        XCTAssertEqual(model.issue, .duplicateName)
        XCTAssertEqual(try fixture.library.load().selectedID, original.id)
        XCTAssertTrue(model.save(name: "Updated"))
        XCTAssertEqual(model.catalog.previousID, original.id)
        model.select(model.catalog.previous)
        try await until { !model.busy }
        XCTAssertEqual(try fixture.library.load().selectedID, original.id)
        XCTAssertTrue(try Data(contentsOf: file) == saved)
        model.prepare(.link(Data("unrelated".utf8), credential: file, issuer: nil, origin: nil))
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .link)
        XCTAssertEqual(model.catalog.selectedID, original.id)
        let relaunched = ClientModel(library: fixture.library)
        XCTAssertEqual(relaunched.catalog.selectedID, original.id)
        XCTAssertEqual(relaunched.phase, .stopped)
    }

    func testImportIssuesStayWithTheirOwnRevision() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.issue = .addressInUse
        model.beginImport()
        XCTAssertNil(model.issue)
        model.prepare(.link(Data(), credential: fixture.yaml, issuer: nil, origin: nil))
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .link)
        model.endImport()
        XCTAssertEqual(model.issue, .addressInUse)
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Separate copy"))
        model.endImport()
        XCTAssertNil(model.issue)
        XCTAssertTrue(model.canStart)
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertEqual(model.candidate?.duplicateName, "Separate copy")
        model.endImport()
        let files = try FileManager.default.contentsOfDirectory(atPath: fixture.library.root.path)
        XCTAssertEqual(files.count, 2)
        XCTAssertEqual(model.catalog.selected?.name, "Separate copy")
    }

    func testBusyPortRetryIsExplicitAndLastsOneSession() async throws {
        let fixture = try LocalFixture()
        let reserved = socket(AF_INET, SOCK_STREAM, 0)
        guard reserved >= 0 else { throw LocalIssue.localIO }
        defer { Darwin.close(reserved) }
        let port = try reserveLocalPort(reserved)
        XCTAssertEqual(Darwin.listen(reserved, 1), 0)
        let text = try String(contentsOf: fixture.yaml, encoding: .utf8)
        let source = text.replacingOccurrences(
            of: "127.0.0.1:0", with: "127.0.0.1:\(port)", range: try XCTUnwrap(text.range(of: "127.0.0.1:0")))
        try source.write(to: fixture.yaml, atomically: false, encoding: .utf8)
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reserved"))
        let file = fixture.library.client(for: try XCTUnwrap(model.catalog.selected))
        let initial = try Data(contentsOf: file)
        model.retryWithFreePorts()
        XCTAssertEqual(model.phase, .stopped)
        for attempt in 1...2 {
            model.start()
            try await until { model.issue != nil || model.phase == .running }
            XCTAssertEqual(model.issue, .addressInUse)
            XCTAssertNil(model.listeners)
            if attempt == 2 { break }
            model.retryWithFreePorts()
            try await until { model.issue != nil || model.phase == .running }
            XCTAssertNil(model.issue)
            let socks = try XCTUnwrap(model.listeners?.socks)
            XCTAssertNotEqual(socks, "127.0.0.1:\(port)")
            XCTAssertNotNil(model.listeners?.http)
            XCTAssertTrue(model.notice?.contains("temporary") == true)
            model.stop()
            try await until { model.phase == .stopped }
        }
        XCTAssertTrue(try Data(contentsOf: file) == initial)
        await model.shutdown()
    }

    func testListeningAndStopAreLocalAndReleaseBothAddresses() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Private fixture"))
        for cycle in 0...1 {
            model.start()
            try await until { model.phase == .running || model.issue != nil }
            XCTAssertNil(model.issue)
            let listeners = try XCTUnwrap(model.listeners)
            let http = try XCTUnwrap(listeners.http)
            let testBoard = NSPasteboard.withUniqueName()
            defer { testBoard.releaseGlobally() }
            model.copyAddress(http, to: testBoard)
            XCTAssertEqual(testBoard.string(forType: .string), http)
            model.copyAddress("unrelated", to: testBoard)
            XCTAssertEqual(testBoard.string(forType: .string), http)
            let ports = try [listeners.socks, http].map {
                try XCTUnwrap(UInt16($0.split(separator: ":").last ?? ""))
            }
            for port in ports {
                XCTAssertNotEqual(port, 0)
                XCTAssertThrowsError(try freePort(port))
            }
            let first = try XCTUnwrap(model.sample)
            try await until { (model.latest?.time ?? first) > first }
            XCTAssertEqual(model.sample, first, "an idle poll must not redraw the session")
            let report = try XCTUnwrap(model.report)
            XCTAssertNil(report.activity.tcpAdmitted)
            XCTAssertNil(report.activity.udpFirstReply)
            XCTAssertEqual(report.tcp.activeRelays, 0)
            XCTAssertFalse(report.h3Datagrams?.finishedTraffic ?? true)
            let url = fixture.folder.appending(path: "report-\(cycle).json")
            try model.export(to: url)
            XCTAssertThrowsError(try model.export(to: url))
            let summary = try String(contentsOf: url, encoding: .utf8)
            let values = try XCTUnwrap(
                try JSONSerialization.jsonObject(with: Data(summary.utf8)) as? [String: Any])
            XCTAssertEqual(Set(values.keys), ["menu_schema", "final_sample", "report"])
            XCTAssertEqual(values["final_sample"] as? Bool, false)
            let rawReport = try XCTUnwrap(values["report"] as? [String: Any])
            func withEvent(sequence: Int, age: Int) throws -> Report {
                var edited = rawReport
                edited["activity"] = ["tcp_requested": ["sequence": sequence, "age_ms": age]]
                return try JSONDecoder.maverick.decode(
                    Report.self, from: JSONSerialization.data(withJSONObject: edited))
            }
            let request = try withEvent(sequence: 1, age: 0)
            XCTAssertFalse(request.sameActivity(as: report))
            XCTAssertTrue(try withEvent(sequence: 1, age: 2000).sameActivity(as: request))
            XCTAssertFalse(try withEvent(sequence: 2, age: 2000).sameActivity(as: request))
            var extra = rawReport
            extra["private"] = "unexpected-source"
            let encoded = try JSONSerialization.data(withJSONObject: extra)
            let sanitized = try JSONDecoder.maverick.decode(Report.self, from: encoded)
            XCTAssertThrowsError(try sanitized.summary(version: "wrong version", final: true))
            let exported = try sanitized.summary(version: fixture.core.version, final: true)
            XCTAssertFalse(String(decoding: exported, as: UTF8.self).contains("unexpected-source"))
            for privateText in [
                "Private fixture", "127.0.0.1", "localhost", "listeners", "mv1_", "credential",
                fixture.folder.path,
            ] {
                XCTAssertFalse(summary.contains(privateText))
            }
            let permissions =
                try FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int
            XCTAssertEqual(permissions, 0o600)
            if cycle == 0 { model.stop() } else { await model.shutdown() }
            try await until { model.phase == .stopped }
            XCTAssertNil(model.listeners)
            XCTAssertTrue(model.finalSample)
            XCTAssertNil(model.issue)
            for port in ports { XCTAssertEqual(try freePort(port), port) }
        }
    }

    #if DEBUG
        func testChildLossDoesNotReportAHealthyClient() async throws {
            let fixture = try LocalFixture()
            let staged = try await fixture.library.prepare(.yaml(fixture.yaml))
            let catalog = try fixture.library.save(staged, name: "test", in: Catalog())
            let session = ClientSession(core: fixture.core)
            var address: String?
            var result: LocalIssue?
            let dir = fixture.library.directory(for: try XCTUnwrap(catalog.selected))
            try session.start(in: dir) { event in
                if case .listening(let ports, _) = event { address = ports.socks }
            } onEnd: {
                result = $0
            }
            try await until { address != nil || result != nil }
            let port = try XCTUnwrap(UInt16(try XCTUnwrap(address).split(separator: ":").last ?? ""))
            let pid = try XCTUnwrap(session.testChildID)
            guard pid > 1 else { throw LocalIssue.missing }
            XCTAssertEqual(Darwin.kill(pid, SIGKILL), 0)
            try await until { result != nil }
            XCTAssertEqual(result, .interrupted)
            XCTAssertEqual(try freePort(port), port)
            await session.stop()
        }
    #endif
}
