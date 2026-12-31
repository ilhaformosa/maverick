import AppKit
import CoreImage
import Darwin
import Foundation
import SwiftUI
import XCTest
import os

@testable import MaverickMenu

final class LocalFixture {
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
        // Use local listeners with OS-assigned ports. A rejected local
        // handshake must never attempt to contact the passive endpoint.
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
    @nonobjc func until(_ condition: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(12)
        while !condition() {
            guard ContinuousClock.now < deadline else { throw LocalIssue.timeout }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    func testBuildLabelDistinguishesPackagesWithTheSameVersions() {
        let info = ["CFBundleShortVersionString": "1.7.1", "CFBundleVersion": "1700000000"]
        let first = BuildLabel(core: "1.16.0", info: info)
        XCTAssertEqual(first.summary, "Menu 1.7.1 · Build 1700000000 · Core 1.16.0 · Experimental")
        var next = info
        next["CFBundleVersion"] = "1700000001"
        XCTAssertNotEqual(first.summary, BuildLabel(core: "1.16.0", info: next).summary)
        next["CFBundleVersion"] = ""
        XCTAssertEqual(
            BuildLabel(core: "1.16.0", info: next).summary,
            "Menu 1.7.1 · Build unavailable · Core 1.16.0 · Experimental")
        XCTAssertEqual(
            BuildLabel(core: "", info: [:]).summary,
            "Menu unavailable · Build unavailable · Core unavailable · Experimental")
    }

    func testBuildLabelLeavesRoomForControlsInTheSmallestSidebar() {
        // The split view probes the sidebar at zero size. Wrapping one
        // character per line can push Start and Stop outside the window.
        let info = ["CFBundleShortVersionString": "1.7.1", "CFBundleVersion": "1700000000"]
        for view in [
            BuildLabel(core: "1.16.0", info: info), BuildLabel(core: "", info: [:]),
            BuildLabel(core: "1.13.0"), BuildLabel(core: ""),
        ] {
            let label = NSHostingController(rootView: view)
            let minimum = label.sizeThatFits(in: .zero)
            XCTAssertLessThanOrEqual(minimum.height, 100)
            let narrow = label.sizeThatFits(in: CGSize(width: 142, height: 100))
            XCTAssertLessThanOrEqual(narrow.width, 142)
            XCTAssertLessThanOrEqual(narrow.height, 100)
        }
    }

    func testLibraryNoticeFitsTheSmallDashboard() throws {
        let fixture = try LocalFixture()
        let folder = fixture.library.root.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let client = ClientModel(library: fixture.library)
        XCTAssertFalse(client.libraryReady)
        func checkWarning() {
            // A split view also proposes a zero size to measure the minimum.
            // A tall warning would push the header and profile list offscreen.
            let notice = NSHostingController(rootView: LibraryNotice(client: client))
            let minimum = notice.sizeThatFits(in: .zero)
            XCTAssertLessThan(minimum.height, 160)
            XCTAssertLessThan(minimum.width, 430)
            let large = NSHostingController(rootView: LibraryNotice(client: client).font(.title2))
            let proposed = large.sizeThatFits(in: CGSize(width: 430, height: 140))
            XCTAssertGreaterThan(proposed.height, 20)
            XCTAssertLessThanOrEqual(proposed.height, 140)
        }
        checkWarning()
        client.repair(fromBackup: false)
        XCTAssertTrue(client.libraryReady)
        XCTAssertEqual(client.recovery.count, 1)
        checkWarning()
    }

    func testCancelReviewAndRetryWithOriginalFiles() async throws {
        let fixture = try LocalFixture()
        let bytes = try Data(contentsOf: fixture.yaml)
        let model = ClientModel(library: fixture.library)
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        XCTAssertTrue(model.busy)
        await model.cancelImport()
        model.endImport()
        XCTAssertFalse(model.busy)
        XCTAssertNil(model.candidate)
        XCTAssertNil(model.reviewProgress)
        XCTAssertTrue(model.catalog.profiles.isEmpty)
        model.beginImport()
        let link = fixture.folder.appending(path: "link")
        model.checkLink(file: link, text: "") { _, _ in XCTFail("Cancelled link was applied") }
        XCTAssertTrue(model.busy)
        XCTAssertFalse(model.canQuitNow)
        await model.cancelImport()
        model.endImport()
        XCTAssertTrue(model.canQuitNow)
        XCTAssertNil(model.reviewProgress)
        model.beginImport()
        var decoded = false
        model.checkLink(file: link, text: "") { _, _ in decoded = true }
        try await until { !model.busy }
        XCTAssertTrue(decoded)
        model.endImport()
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertNotNil(model.candidate)
        await model.cancelImport()
        model.endImport()
        XCTAssertNil(model.candidate)
        XCTAssertTrue(try Data(contentsOf: fixture.yaml) == bytes)
        XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: fixture.library.root.path).isEmpty)
    }

    private func fits<V: View>(_ content: V, _ label: String, width: CGFloat = 430) {
        let controller = NSHostingController(
            rootView: content.font(.title3).dynamicTypeSize(.accessibility1))
        let size = controller.sizeThatFits(in: CGSize(width: width, height: 490))
        XCTAssertGreaterThan(size.height, 10, label)
        XCTAssertLessThanOrEqual(size.width, width, label)
        XCTAssertLessThanOrEqual(size.height, 490, label)
    }

    func testNarrowViewsWithLargeText() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        fits(Welcome(client: model), "first use")
        fits(LocalCheck(client: model), "local check")
        model.beginImport()
        fits(ImportView(client: model), "file picker")
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        fits(ImportView(client: model), "save or use once")
        XCTAssertTrue(model.save(name: String(repeating: "Word ", count: 12)))
        model.endImport()
        fits(ScrollView { Overview(client: model) }, "offline identity", width: 305)
        let item = try XCTUnwrap(model.catalog.selected)
        fits(LibraryView(client: model), "library")
        fits(ScrollView { ProfileDetail(client: model) }, "profile")
        model.beginImport(updating: item, ports: true)
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertNotNil(model.preview)
        fits(ImportView(client: model), "ports")
        model.prepare(.ports(item, Ports(socks: try freePort(), http: 0, dns: nil)))
        try await until { !model.busy }
        XCTAssertNotNil(model.candidate?.previous)
        fits(ImportView(client: model), "revision changes")
        model.endImport()
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertTrue(model.availableListeners != nil)
        // At minimum width the sidebar and margins can leave about 305 points.
        fits(ScrollView { Overview(client: model) }, "live addresses", width: 305)
        fits(AppGuide(client: model), "app setup")
        do {
            try await checkIncompleteHandshake(model)
        } catch {
            await stop(model)
            throw error
        }
        model.guide = true
        model.trafficCheck.begin(for: .socks)
        model.guideEntry = .http
        fits(AppGuide(client: model), "checking a different listener")
        model.trafficCheck.end(.sleep)
        fits(AppGuide(client: model), "interrupted check")
        model.guide = false
        fits(ScrollView { ActivityLog(client: model) }, "last check", width: 305)
        await stop(model)
    }

    private func connectToSOCKS(_ model: ClientModel) throws -> Int32 {
        let port = Ports(try XCTUnwrap(model.availableListeners)).socks
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw LocalIssue.localIO }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard connected == 0 else {
            Darwin.close(fd)
            throw LocalIssue.localIO
        }
        return fd
    }

    private func checkIncompleteHandshake(_ model: ClientModel) async throws {
        let before = try XCTUnwrap(model.report)
        let fd = try connectToSOCKS(model)
        defer { Darwin.close(fd) }
        // A connection accepted before the check can close without sending a greeting.
        model.refresh()
        try await until { model.report?.local.socksAccepted == 1 }
        let accepted = try XCTUnwrap(model.report)
        XCTAssertEqual(accepted.local.socksInvalid, 0)
        guard shutdown(fd, SHUT_WR) == 0 else { throw LocalIssue.localIO }
        model.refresh()
        try await until { model.report?.local.socksInvalid == 1 }
        let summary = try XCTUnwrap(model.summary(at: .now))
        XCTAssertEqual(summary.currentLocalIssue, .socks)
        XCTAssertEqual(HistoryItem.recent(summary.report).first?.title, "Incomplete or invalid SOCKS5 handshake")
        let contact = try XCTUnwrap(ActivityCheck.compare(before, summary.report, for: .socks))
        XCTAssertEqual(contact.tcp, .contact)
        XCTAssertTrue(contact.sawHandshakeIssue)
        let late = try XCTUnwrap(ActivityCheck.compare(accepted, summary.report, for: .socks))
        XCTAssertEqual(late.tcp, .waiting)
        XCTAssertTrue(late.sawHandshakeIssue)
        let other = try XCTUnwrap(ActivityCheck.compare(accepted, summary.report, for: .http))
        XCTAssertEqual(other.tcp, .waiting)
        XCTAssertFalse(other.sawHandshakeIssue)
        XCTAssertTrue(other.otherTraffic)
        XCTAssertEqual(summary.report.tcp.requests, 0)
        XCTAssertNil(summary.report.activity.tcpAdmitted)
        XCTAssertNil(summary.report.latestReply)
        XCTAssertFalse(summary.supportsPreference)
        fits(ScrollView { Overview(client: model) }, "incomplete handshake", width: 305)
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
            XCTAssertEqual(error as? LocalIssue, .pair)
        }
        XCTAssertTrue(try fixture.library.load().profiles.isEmpty)
    }

    func testSelectingAndClearingALinkFileRechecksTheActiveSource() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.beginImport()
        defer { model.endImport() }
        let original = fixture.folder.appending(path: "link")
        let file = fixture.folder.appending(path: "selected")
        try FileManager.default.copyItem(at: original, to: file)
        let credential = fixture.folder.appending(path: "credential")
        var choice = PortableSelection()
        func check() async throws {
            let id = choice.revision
            model.checkLink(file: choice.file, text: choice.text) { data, requirements in
                choice.accept(data, needs: requirements, for: id)
            }
            try await until { !model.busy }
        }

        XCTAssertNil(choice.sourceTitle)
        choice.text = try String(contentsOf: original, encoding: .utf8)
        XCTAssertEqual(choice.sourceTitle, "Pasted link")
        let pasted = choice.revision
        try await check()
        XCTAssertNil(model.issue)
        XCTAssertNil(choice.source)
        choice.credential = credential
        XCTAssertNotNil(choice.source)
        choice.file = file
        XCTAssertEqual(choice.sourceTitle, "Selected file")
        XCTAssertNotEqual(choice.revision, pasted)
        XCTAssertNil(choice.credential)
        XCTAssertNil(choice.requirements)
        try await check()
        choice.credential = credential
        XCTAssertNotNil(choice.source)
        let read = choice.revision
        try Data("invalid".utf8).write(to: file)
        choice.file = file
        XCTAssertNotEqual(choice.revision, read)
        choice.accept(Data(), needs: .init(outer: false, origin: false), for: read)
        XCTAssertNil(choice.requirements, "A late result belongs to the old selection")
        try await check()
        XCTAssertEqual(model.issue, .noQR)
        XCTAssertNil(choice.source)
        // Correct the file in place while valid pasted text is also present.
        let failed = choice.revision
        try Data(contentsOf: original).write(to: file)
        choice.recheck()
        XCTAssertNotEqual(choice.revision, failed)
        XCTAssertEqual(choice.file, file)
        XCTAssertEqual(choice.sourceTitle, "Selected file")
        try await check()
        XCTAssertNil(model.issue)
        XCTAssertNotNil(choice.requirements)
        XCTAssertNil(choice.source)
        choice.credential = credential
        XCTAssertNotNil(choice.source)
        choice.file = nil
        XCTAssertEqual(choice.sourceTitle, "Pasted link")
        XCTAssertNotEqual(choice.revision, pasted)
        try await check()
        XCTAssertNil(model.issue)
        XCTAssertNil(choice.credential)
        choice.credential = credential
        let beforeRetry = choice.revision
        choice.recheck()
        XCTAssertNotEqual(choice.revision, beforeRetry)
        XCTAssertEqual(choice.sourceTitle, "Pasted link")
        XCTAssertNil(choice.requirements)
        XCTAssertNil(choice.credential)
        try await check()
        XCTAssertNil(model.issue)
        XCTAssertNil(choice.source)
        choice.credential = credential
        model.prepare(try XCTUnwrap(choice.source))
        try await until { !model.busy }
        XCTAssertEqual(model.candidate?.source, .portable)
        XCTAssertTrue(model.catalog.profiles.isEmpty)
    }

    func testPortablePortChangesNeverConsumeTheInstalledClient() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let initial = try await library.prepare(fixture.portable())
        let catalog = try library.save(initial, name: "First", in: Catalog())
        let original = try XCTUnwrap(catalog.selected)
        let file = library.client(for: original)
        let before = try Data(contentsOf: file)
        for save in [false, true] {
            let revision = try await library.prepare(
                .ports(original, Ports(socks: 0, http: nil, dns: nil)), updating: original)
            XCTAssertEqual(revision.source, .portable)
            if save {
                let next = try library.save(revision, name: "Second", in: catalog)
                XCTAssertEqual(next.previousID, original.id)
            } else {
                library.discard(revision)
            }
            XCTAssertTrue(try Data(contentsOf: file) == before)
        }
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
        XCTAssertTrue(model.candidate?.preview.identity.address.hasPrefix("127.0.0.1:") == true)
        XCTAssertNil(model.report)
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
        let candidate = try XCTUnwrap(model.candidate)
        let duplicate = await fixture.library.duplicate(for: candidate, in: model.catalog)
        XCTAssertEqual(duplicate?.name, "Separate copy")
        XCTAssertNil(duplicate?.localPorts)
        model.endImport()
        let files = try FileManager.default.contentsOfDirectory(atPath: fixture.library.root.path)
        XCTAssertEqual(files.count, 3)
        XCTAssertEqual(model.catalog.selected?.name, "Separate copy")
    }

    func testFailedSwitchKeepsTheOriginalSelectionAndReviewOpen() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let name = String(repeating: "W", count: 48)
        let existing = try await library.prepare(.yaml(fixture.yaml))
        let first = try library.save(existing, name: "First " + name + " 01", in: Catalog())
        let other = try XCTUnwrap(first.selected)
        let next = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(next, name: "Selected " + name + " 02", in: first)
        let model = ClientModel(library: library)
        model.showLibrary = true
        let file = library.client(for: other)
        let parked = fixture.folder.appending(path: "parked")
        try FileManager.default.moveItem(at: file, to: parked)
        model.select(other, confirmed: true)
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .missingClient)
        XCTAssertTrue(model.showLibrary)
        let reason = try XCTUnwrap(model.message)
        XCTAssertTrue(reason.contains("Could not select “First ") && reason.contains(" 01”"))
        XCTAssertTrue(reason.contains("“Selected ") && reason.contains(" 02” remains selected"))
        XCTAssertTrue(reason.contains(LocalIssue.missingClient.help))
        XCTAssertFalse(reason.contains(name))
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertEqual(model.catalog, saved)
        XCTAssertEqual(try library.load(), saved)
        fits(LibraryView(client: model), "failed profile switch")
        try FileManager.default.moveItem(at: parked, to: file)
        model.select(other, confirmed: true)
        try await until { !model.busy }
        XCTAssertFalse(model.showLibrary)
        XCTAssertNil(model.message)
        XCTAssertEqual(model.catalog.selectedID, other.id)
        XCTAssertEqual(model.catalog.previousID, saved.selectedID)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertNil(model.report)
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertEqual(model.phase, .running)
        model.select(saved.selected, confirmed: true)
        XCTAssertEqual(model.catalog.selectedID, other.id)
        await stop(model)
    }

    func testChoosingAMatchingFileRequiresItsOwnReviewAndKeepsSavedPorts() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let original = try await library.prepare(.yaml(fixture.yaml))
        let first = try library.save(original, name: "Saved", in: Catalog())
        let id = try XCTUnwrap(first.selectedID)
        let port = try freePort()
        let ports = Ports(socks: port, http: 0, dns: nil)
        var preferredPorts = first
        try preferredPorts.change(id) { $0.localPorts = ports }
        try library.persist(preferredPorts, replacing: first)
        let second = try LocalFixture()
        let other = try await library.prepare(.yaml(second.yaml))
        let selected = try library.save(other, name: "Other", in: preferredPorts)
        let model = ClientModel(library: library)
        func review() async throws -> (Candidate, Profile) {
            model.beginImport()
            model.prepare(.yaml(fixture.yaml))
            try await until { !model.busy }
            let candidate = try XCTUnwrap(model.candidate)
            let match = await library.duplicate(for: candidate, in: model.catalog)
            return (candidate, try XCTUnwrap(match))
        }
        let (abandoned, match) = try await review()
        XCTAssertEqual(match.id, id)
        let proposed = Ports(abandoned.preview.identity.listeners)
        XCTAssertEqual(match.localPorts?.changes(from: proposed), ["SOCKS5  Automatic → \(port)"])
        fits(ScrollView { MatchingProfile(profile: match, proposed: proposed, selected: false) {} },
            "saved port differences", width: 305)
        await model.cancelImport()
        model.endImport()
        XCTAssertEqual(model.catalog, selected)

        let (current, saved) = try await review()
        model.select(saved, confirmed: true, matching: abandoned.id)
        XCTAssertEqual(model.issue, .confirmation)
        XCTAssertTrue(model.importing)
        let file = library.client(for: saved)
        let originalBytes = try Data(contentsOf: file)
        try Data(contentsOf: second.yaml).write(to: file)
        model.select(saved, confirmed: true, matching: current.id)
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .matchChanged)
        XCTAssertTrue(model.importing)
        XCTAssertEqual(model.candidate?.id, current.id)
        XCTAssertEqual(try library.load(), selected)
        try originalBytes.write(to: file)
        model.select(saved, confirmed: true, matching: current.id)
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertFalse(model.importing)
        XCTAssertNil(model.candidate)
        XCTAssertFalse(FileManager.default.fileExists(atPath: current.checked.path))
        model.endImport()
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertNil(model.report)
        XCTAssertEqual(model.catalog.selectedID, saved.id)
        XCTAssertEqual(model.catalog.profiles, selected.profiles)
        XCTAssertEqual(Ports(try XCTUnwrap(model.preview?.identity.listeners)), ports)
        XCTAssertTrue(try Data(contentsOf: file) == originalBytes)
    }

    func testFailedRecheckAndRestartRetainOnlyTheEarlierReport() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Checked copy"))
        let file = fixture.library.client(for: try XCTUnwrap(model.catalog.selected))
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertEqual(model.phase, .running)
        await stop(model)
        let last = try XCTUnwrap(model.sample)
        XCTAssertTrue(model.finalSample)
        XCTAssertNil(model.earlierSessionWarning)

        let held = fixture.folder.appending(path: "held.yaml")
        try FileManager.default.moveItem(at: file, to: held)
        model.reviewCurrent()
        try await until { !model.busy }
        XCTAssertNotNil(model.issue)
        XCTAssertNil(model.preview)
        XCTAssertFalse(model.canPrefer)
        XCTAssertTrue(model.hasReport)
        model.start()
        try await until { !model.busy && model.phase == .stopped }
        XCTAssertNotNil(model.issue)
        XCTAssertNil(model.availableListeners)
        XCTAssertFalse(model.canPrefer)
        XCTAssertTrue(model.hasReport)
        XCTAssertEqual(model.sample, last)
        XCTAssertTrue(model.finalSample)
        XCTAssertTrue(model.canExportSummary)
        let earlier = try model.prepareExport()
        XCTAssertTrue(earlier.description.contains("previous session"))
        XCTAssertTrue(earlier.description.contains(last.formatted(date: .abbreviated, time: .standard)))
        fits(ScrollView { ActivityLog(client: model) }, "earlier activity", width: 305)

        try FileManager.default.moveItem(at: held, to: file)
        model.reviewCurrent()
        try await until { !model.busy }
        XCTAssertNotNil(model.preview)
        XCTAssertFalse(model.canPrefer)
        XCTAssertEqual(model.sample, last)
        XCTAssertNotNil(model.earlierSessionWarning)
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertEqual(model.phase, .running)
        XCTAssertNil(model.earlierSessionWarning)
        XCTAssertFalse(try model.prepareExport().description.contains("previous session"))
        let destination = fixture.folder.appending(path: "prior.json")
        try model.export(to: destination, snapshot: earlier)
        let fields = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(contentsOf: destination)) as? [String: Any])
        XCTAssertEqual(Set(fields.keys), ["menu_schema", "final_sample", "report"])
        XCTAssertEqual(fields["final_sample"] as? Bool, true, "Keep the reading shown when the panel opened")
        await model.shutdown()
    }

    func testFirstPortPreviewFailureSurvivesCancelAndClearsOnRecheck() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let initial = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(initial, name: "Home", in: Catalog())
        let profile = try XCTUnwrap(saved.selected)
        let model = ClientModel(library: library)
        let file = library.client(for: profile)
        let held = fixture.folder.appending(path: "unavailable")
        try FileManager.default.moveItem(at: file, to: held)
        XCTAssertNil(model.preview)
        XCTAssertTrue(model.canOpenProfileSheet)
        model.beginImport(updating: profile, ports: true)
        XCTAssertFalse(model.canOpenProfileSheet)
        try await until { !model.busy }
        XCTAssertNotNil(model.issue)
        await model.cancelImport()
        model.endImport()
        XCTAssertEqual(model.issue, .comparison)
        XCTAssertNil(model.preview)
        model.beginImport(updating: profile, ports: true)
        try await until { !model.busy }
        XCTAssertNotNil(model.issue)
        try FileManager.default.moveItem(at: held, to: file)
        model.reviewCurrent(announce: false)
        try await until { !model.busy }
        XCTAssertNotNil(model.preview)
        await model.cancelImport()
        model.endImport()
        XCTAssertNil(model.issue)
        XCTAssertEqual(try library.load(), saved)
    }

    private func failedOneTimeUpdate(_ fixture: LocalFixture) async throws -> (ClientModel, Catalog, UUID) {
        let files = FileManager.default
        let alias = fixture.folder.appending(path: "fixture-helper")
        try files.createSymbolicLink(at: alias, withDestinationURL: fixture.core.executable)
        let library = ProfileLibrary(
            root: fixture.library.root, core: CoreProgram(executable: alias, version: fixture.core.version))
        let initial = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(initial, name: "Original", in: Catalog())
        let profile = try XCTUnwrap(saved.selected)
        let model = ClientModel(library: library)
        model.beginImport(updating: profile)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        let firstID = try XCTUnwrap(model.candidate?.id)

        // Exit before the first status, without relying on a timing race.
        // Only the fixture's link is changed. The bundled core stays intact.
        try files.removeItem(at: alias)
        try files.createSymbolicLink(at: alias, withDestinationURL: URL(fileURLWithPath: "/usr/bin/false"))
        XCTAssertTrue(model.useOnce(confirmedID: firstID))
        try await until { model.phase == .stopped }
        XCTAssertEqual(model.issue, .onceFailed)
        XCTAssertTrue(model.importing)
        XCTAssertNil(model.candidate)
        try files.removeItem(at: alias)
        try files.createSymbolicLink(at: alias, withDestinationURL: fixture.core.executable)
        return (model, saved, firstID)
    }

    func testCancelledLinkAfterFailedTrialKeepsTheSessionWarning() async throws {
        let fixture = try LocalFixture()
        let (model, saved, _) = try await failedOneTimeUpdate(fixture)
        let failure = try XCTUnwrap(model.message)
        model.checkLink(file: nil, text: "invalid") { _, _ in XCTFail("Invalid link passed") }
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .link)
        await model.cancelImport()
        model.endImport()
        XCTAssertEqual(model.issue, .onceFailed)
        XCTAssertEqual(model.message, failure)
        XCTAssertEqual(model.catalog, saved)
        XCTAssertEqual(try fixture.library.load(), saved)
    }

    func testFailedOneTimeUpdateCannotConfirmAnotherReview() async throws {
        let fixture = try LocalFixture()
        let (model, saved, firstID) = try await failedOneTimeUpdate(fixture)
        let library = fixture.library
        model.prepare(try fixture.portable())
        try await until { !model.busy }
        let secondID = try XCTUnwrap(model.candidate?.id)
        XCTAssertNotEqual(secondID, firstID)
        XCTAssertFalse(model.useOnce(confirmedID: firstID))
        XCTAssertEqual(model.issue, .confirmation)
        XCTAssertFalse(model.save(name: "Replacement", confirmedID: firstID))
        XCTAssertEqual(model.issue, .confirmation)
        XCTAssertEqual(try library.load(), saved)
        XCTAssertTrue(model.save(name: "Replacement", confirmedID: secondID))
        model.endImport()
        XCTAssertTrue(model.catalog.selected?.isTrial == true)
    }

    func testFailedSelectionChecksDuringUpdateAndStartup() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let model = ClientModel(library: library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Saved copy"))
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertEqual(model.phase, .running)
        await stop(model)
        let previous = try XCTUnwrap(model.sample)
        let selected = try XCTUnwrap(model.catalog.selected)
        let file = library.client(for: selected)
        let parked = fixture.folder.appending(path: "offline")
        let files = FileManager.default
        let index = library.root.appending(path: "profiles.json")
        let original = try Data(contentsOf: index)

        // A bad proposal alone does not invalidate the installed copy.
        model.beginImport(updating: selected)
        model.prepare(.yaml(parked))
        try await until { !model.busy }
        XCTAssertNotNil(model.issue)
        XCTAssertNotEqual(model.issue, .comparison)
        model.endImport()
        XCTAssertNil(model.issue)
        XCTAssertNotNil(model.preview)

        for changePorts in [false, true] {
            model.beginImport(updating: selected, ports: changePorts)
            try files.moveItem(at: file, to: parked)
            if changePorts {
                model.prepare(.ports(selected, Ports(socks: try freePort(), http: 0, dns: nil)))
            } else {
                model.prepare(.yaml(fixture.yaml))
            }
            try await until { !model.busy }
            XCTAssertEqual(model.issue, .comparison)
            XCTAssertNil(model.candidate)
            await model.cancelImport()
            model.endImport()
            XCTAssertEqual(model.issue, .comparison)
            XCTAssertNil(model.preview)
            XCTAssertEqual(model.sample, previous)
            XCTAssertTrue(model.canExportSummary)

            try files.moveItem(at: parked, to: file)
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNotNil(model.preview)
            XCTAssertNil(model.issue)
        }

        // The selected list may become unreadable after the window opens.
        try files.moveItem(at: index, to: parked)
        try files.createDirectory(at: index, withIntermediateDirectories: false)
        model.start()
        try await until { !model.busy && model.phase == .stopped }
        XCTAssertEqual(model.issue, .library)
        XCTAssertEqual(model.sample, previous)
        XCTAssertNil(model.listeners)
        try files.removeItem(at: index)
        try files.moveItem(at: parked, to: index)
        model.discover()
        XCTAssertNil(model.issue)
        XCTAssertEqual(model.sample, previous)
        XCTAssertEqual(try Data(contentsOf: index), original)
        XCTAssertTrue(model.canStart)
        await model.shutdown()
    }

    func testChangedSavedProfileStopsBeforeStartAndFreePortRetry() async throws {
        for retry in [false, true] {
            let fixture = try LocalFixture()
            let other = try LocalFixture()
            let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
            guard socket >= 0 else { throw LocalIssue.localIO }
            defer { Darwin.close(socket) }
            if retry {
                let port = try reserveLocalPort(socket)
                XCTAssertEqual(Darwin.listen(socket, 1), 0)
                let text = try String(contentsOf: fixture.yaml, encoding: .utf8)
                let range = try XCTUnwrap(text.range(of: "127.0.0.1:0"))
                try text.replacingCharacters(in: range, with: "127.0.0.1:\(port)")
                    .write(to: fixture.yaml, atomically: false, encoding: .utf8)
            }
            let model = ClientModel(library: fixture.library)
            model.prepare(.yaml(fixture.yaml))
            try await until { !model.busy }
            XCTAssertTrue(model.save(name: "Local"))
            let original = model.catalog
            let selected = try XCTUnwrap(original.selected)
            let file = fixture.library.client(for: selected)
            let index = fixture.library.root.appending(path: "profiles.json")
            let saved = try Data(contentsOf: index)
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertNotNil(model.preview)
            if retry {
                model.start()
                try await until { model.canRetryWithFreePorts || model.phase == .running }
                XCTAssertEqual(model.issue, .addressInUse)
            }

            let restored = try Data(contentsOf: other.yaml)
            try restored.write(to: file)
            if retry { model.retryWithFreePorts() } else { model.start() }
            try await until { !model.busy && model.phase != .starting }
            XCTAssertEqual(model.issue, .reviewChanged)
            XCTAssertEqual(model.phase, .stopped)
            XCTAssertNil(model.preview)
            XCTAssertNil(model.listeners)
            XCTAssertFalse(model.hasReport)
            XCTAssertFalse(model.canPrefer)
            XCTAssertEqual(model.catalog, original)
            XCTAssertTrue(try Data(contentsOf: index) == saved)
            XCTAssertTrue(try Data(contentsOf: file) == restored)
            model.issue = nil
            XCTAssertTrue(model.needsStartReview)
            XCTAssertFalse(model.canStart)
            XCTAssertFalse(model.canRetryWithFreePorts)
            XCTAssertNotNil(model.profileReviewGuidance)

            // Changing ports cannot dismiss an outstanding review.
            XCTAssertFalse(model.canChangePorts)
            model.beginImport(updating: selected, ports: true)
            XCTAssertFalse(model.importing)
            XCTAssertFalse(model.canStart)
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertTrue(model.canStart)
            XCTAssertFalse(model.canRetryWithFreePorts)
            model.start()
            try await until { model.phase == .running || model.issue != nil }
            XCTAssertEqual(model.phase, .running)
            XCTAssertFalse(model.temporary)
            await model.shutdown()
            XCTAssertTrue(try Data(contentsOf: file) == restored)
        }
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
        XCTAssertTrue(model.useOnce())
        model.endImport()
        try await until { model.phase == .stopped }
        XCTAssertEqual(model.issue, .onceBusy)
        XCTAssertNil(model.listeners)
        XCTAssertNil(model.catalog.selected)
        XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: fixture.library.root.path).isEmpty)
        // A bind failure while the review sheet is open permits an explicit retry.
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.useOnce())
        try await until { model.phase == .stopped }
        XCTAssertEqual(model.issue, .addressInUse)
        XCTAssertNotNil(model.candidate)
        model.issue = nil
        XCTAssertTrue(model.oncePortConflict)
        XCTAssertTrue(model.useOnce(freePorts: model.oncePortConflict))
        XCTAssertFalse(model.oncePortConflict)
        try await until { model.phase == .running || model.phase == .stopped }
        XCTAssertEqual(model.phase, .running)
        XCTAssertTrue(model.temporary)
        model.endImport()
        await stop(model)
        XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: fixture.library.root.path).isEmpty)
        model.beginImport()
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reserved"))
        model.endImport()
        let file = fixture.library.client(for: try XCTUnwrap(model.catalog.selected))
        let initial = try Data(contentsOf: file)
        model.retryWithFreePorts()
        XCTAssertEqual(model.phase, .stopped)
        for attempt in 1...2 {
            model.start()
            try await until { model.issue != nil || model.phase == .running }
            XCTAssertEqual(model.issue, .addressInUse)
            XCTAssertNil(model.listeners)
            if attempt == 2 {
                XCTAssertTrue(model.hasReport)
                XCTAssertTrue(model.finalSample)
                XCTAssertFalse(model.canPrefer)
                XCTAssertNil(model.availableListeners)
                let previous = fixture.folder.appending(path: "previous.json")
                try model.export(to: previous)
                XCTAssertTrue(FileManager.default.fileExists(atPath: previous.path))
                break
            }
            model.rename(try XCTUnwrap(model.catalog.selected), to: "Renamed while busy")
            XCTAssertEqual(model.issue, .addressInUse)
            XCTAssertTrue(model.canRetryWithFreePorts)
            fits(MessageBar(client: model), "port retry")
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertTrue(model.canRetryWithFreePorts)
            model.practice()
            try await until { !model.busy }
            XCTAssertTrue(PathResult.complete(model.practiceChecks))
            XCTAssertFalse(model.canRetryWithFreePorts, "Wait for the local check sheet to close")
            model.showChecks = false
            XCTAssertTrue(model.canRetryWithFreePorts)
            model.retryWithFreePorts()
            try await until { model.issue != nil || model.phase == .running }
            XCTAssertNil(model.issue)
            let socks = try XCTUnwrap(model.listeners?.socks)
            XCTAssertNotEqual(socks, "127.0.0.1:\(port)")
            XCTAssertNotNil(model.listeners?.http)
            XCTAssertTrue(model.notice?.contains("temporary") == true)
            XCTAssertTrue(model.portNotice?.contains("Temporary") == true)
            model.stop()
            try await until { model.phase == .stopped }
            XCTAssertFalse(model.canRetryWithFreePorts)
        }
        XCTAssertTrue(model.canRetryWithFreePorts)
        let saved = try XCTUnwrap(model.catalog.selected)
        model.select(nil)
        try await until { !model.busy }
        model.select(saved)
        try await until { !model.busy }
        XCTAssertTrue(model.canStart)
        XCTAssertFalse(model.canRetryWithFreePorts)
        XCTAssertFalse(model.hasReport, "Changing the selection clears the previous reading")
        XCTAssertTrue(try Data(contentsOf: file) == initial)
        await model.shutdown()
    }

    func testConfirmedPortsSurviveOnlyTheSameBusyPortRetry() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let original = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(original, name: "Saved", in: Catalog())
        let selected = try XCTUnwrap(saved.selected)
        let model = ClientModel(library: library)
        let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard socket >= 0 else { throw LocalIssue.localIO }
        defer { Darwin.close(socket) }
        let busy = try reserveLocalPort(socket)
        XCTAssertEqual(Darwin.listen(socket, 1), 0)
        model.beginImport(updating: selected, ports: true)
        try await until { !model.busy }
        let proposal = ImportSource.ports(selected, Ports(socks: busy, http: 0, dns: nil))
        model.prepare(proposal)
        try await until { !model.busy }
        let previous = try XCTUnwrap(model.candidate?.id)
        model.discard()
        model.prepare(proposal)
        try await until { !model.busy }
        let current = try XCTUnwrap(model.candidate?.id)
        XCTAssertNotEqual(current, previous)
        XCTAssertFalse(model.savePorts(confirmedID: previous))
        XCTAssertEqual(model.issue, .confirmation)
        XCTAssertTrue(model.useOnce(confirmedID: current))
        try await until { model.phase == .stopped }
        XCTAssertTrue(model.oncePortConflict)
        XCTAssertEqual(model.candidate?.id, current)
        XCTAssertTrue(model.useOnce(confirmedID: current, freePorts: true))
        try await until { model.phase == .running || model.phase == .stopped }
        XCTAssertEqual(model.phase, .running)
        XCTAssertFalse(model.canOpenProfileSheet)
        model.endImport()
        await stop(model)
        XCTAssertTrue(model.canOpenProfileSheet)
        XCTAssertEqual(try library.load(), saved)
    }

    func testListeningAndStopAreLocalAndReleaseBothAddresses() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        let name = "Private fixture with an unusually long display name · 27"
        XCTAssertTrue(model.save(name: name))
        XCTAssertTrue(model.menuProfileName?.hasSuffix(" · 27") == true)
        XCTAssertEqual(model.menuProfileName?.count, 30)
        XCTAssertEqual(model.revisionStatus, "Next start · Revision 1")
        var previous: Listeners?
        for cycle in 0...1 {
            XCTAssertNil(model.portNotice)
            model.toggleProxy()
            try await until { model.phase == .running || model.issue != nil }
            XCTAssertNil(model.issue)
            let listeners = try XCTUnwrap(model.listeners)
            XCTAssertEqual(model.menuIcon, "arrow.left.arrow.right.circle.fill")
            XCTAssertEqual(model.revisionStatus, "Now and on restart · Revision 1")
            let changed = previous.map { $0 != listeners } ?? false
            XCTAssertEqual(model.changedPorts, changed)
            XCTAssertEqual(
                model.portNotice,
                changed
                    ? "Check the local addresses and update your app’s proxy settings if needed."
                    : "Automatic ports can change on restart")
            previous = listeners
            let http = try XCTUnwrap(listeners.http)
            let testBoard = NSPasteboard.withUniqueName()
            defer { testBoard.releaseGlobally() }
            XCTAssertEqual(model.guideEntry, .socks)
            XCTAssertNil(model.guideCopy)
            model.copyAddress(http, to: testBoard)
            XCTAssertEqual(testBoard.string(forType: .string), http)
            XCTAssertEqual(model.guideEntry, .http)
            XCTAssertEqual(model.guideCopy, "HTTP CONNECT full address")
            model.copyAddress("unrelated", to: testBoard)
            XCTAssertEqual(testBoard.string(forType: .string), http)
            XCTAssertEqual(model.guideEntry, .http)
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            // Both listeners use the same host. The source address identifies the choice.
            model.guideEntry = .socks
            XCTAssertTrue(model.copyAddress(http, part: .host, to: testBoard))
            XCTAssertEqual(testBoard.string(forType: .string), "127.0.0.1")
            XCTAssertEqual(model.guideEntry, .http)
            XCTAssertTrue(model.copyAddress(listeners.socks, to: testBoard))
            XCTAssertEqual(model.guideEntry, .socks)
            XCTAssertEqual(model.notice, "Copied \(listeners.socks) to the clipboard.")
            // Open the guide after copying in Overview, then change the proxy type.
            model.guide = true
            model.trafficCheck.begin(for: model.guideEntry)
            let checking = try XCTUnwrap(model.trafficCheck.activeID)
            model.trafficCheck.read(model.latest?.report)
            model.guideEntry = .http
            XCTAssertEqual(model.trafficCheck.activeID, checking)
            XCTAssertEqual(model.trafficCheck.entry, .socks)
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            XCTAssertTrue(model.copyAddress(http, part: .port, to: testBoard))
            XCTAssertEqual(model.guideEntry, .http)
            let httpPort = String(http.split(separator: ":").last ?? "")
            XCTAssertEqual(testBoard.string(forType: .string), httpPort)
            XCTAssertEqual(model.guideCopy, "HTTP CONNECT port")
            model.guide = false
            XCTAssertEqual(model.trafficCheck.phase, .incomplete(.guideClosed))
            XCTAssertNil(model.trafficCheck.result)
            XCTAssertNil(model.trafficCheck.activeID)
            XCTAssertEqual(model.message, "Copied \(httpPort) to the clipboard.")
            // A menu copy of the same protocol also replaces the guide's field.
            model.guide = true
            XCTAssertEqual(model.trafficCheck.entry, .socks)
            model.trafficCheck.begin(for: model.guideEntry)
            XCTAssertEqual(model.trafficCheck.entry, .http)
            XCTAssertNotEqual(model.trafficCheck.activeID, checking)
            XCTAssertTrue(model.copyAddress(http, to: testBoard))
            XCTAssertEqual(model.guideCopy, "HTTP CONNECT full address")
            XCTAssertEqual(model.notice, "Copied \(http) to the clipboard.")
            XCTAssertEqual(testBoard.string(forType: .string), http)
            XCTAssertEqual(AddressPart.host.value(in: "[::1]:9"), "::1")
            XCTAssertFalse(model.copyAddress("unrelated", part: .port, to: testBoard))
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            XCTAssertTrue(model.copyAddress(http, part: .port, to: testBoard))
            let ports = try [listeners.socks, http].map {
                try XCTUnwrap(UInt16($0.split(separator: ":").last ?? ""))
            }
            for port in ports {
                XCTAssertNotEqual(port, 0)
                XCTAssertThrowsError(try freePort(port))
            }
            let first = try XCTUnwrap(model.sample)
            let lines = model.menuLines
            XCTAssertEqual(lines, ["TCP · Waiting for an app", "UDP · No datagrams yet"])
            XCTAssertTrue(try XCTUnwrap(model.summary(at: .now)).waitingForFirstApp)
            let read = try XCTUnwrap(model.latest?.time)
            model.updateMenu(at: read.addingTimeInterval(7))
            XCTAssertEqual(model.trafficCheck.phase, .incomplete(.status))
            XCTAssertNil(model.trafficCheck.result)
            XCTAssertTrue(model.menuLines.isEmpty)
            XCTAssertEqual(model.statusTitle, "Status unavailable")
            XCTAssertTrue(try model.prepareExport().description.contains("overdue"))
            XCTAssertFalse(try XCTUnwrap(model.summary(at: read.addingTimeInterval(7))).waitingForFirstApp)
            XCTAssertEqual(model.menuIcon, "exclamationmark.circle")
            XCTAssertNil(model.availableListeners)
            XCTAssertNil(model.addressCopy, "Do not revive the old confirmation when status returns")
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            XCTAssertFalse(model.copyAddress(http, to: testBoard))
            XCTAssertFalse(model.copyAddress(listeners.socks, to: testBoard))
            XCTAssertEqual(model.guideEntry, .http)
            XCTAssertEqual(testBoard.string(forType: .string), httpPort)
            try await until { (model.latest?.time ?? first) > read && !model.statusOverdue }
            XCTAssertEqual(model.availableListeners, listeners)
            XCTAssertEqual(model.trafficCheck.phase, .incomplete(.status))
            XCTAssertEqual(model.guideEntry, .http)
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            model.guide = false
            XCTAssertEqual(model.sample, first, "an idle poll must not redraw the session")
            XCTAssertEqual(model.statusTitle, "Listening")
            XCTAssertFalse(try model.prepareExport().description.contains("overdue"))
            XCTAssertEqual(model.menuLines, lines)
            let beforeCheck = model.latest?.time
            let fresh = await model.readingForCheck()
            XCTAssertNotNil(fresh)
            XCTAssertNotEqual(model.latest?.time, beforeCheck)
            let report = try XCTUnwrap(model.report)
            XCTAssertNil(report.activity.tcpAdmitted)
            XCTAssertNil(report.activity.udpFirstReply)
            XCTAssertEqual(report.tcp.activeRelays, 0)
            XCTAssertFalse(report.h3Datagrams?.finishedTraffic ?? true)
            let url = fixture.folder.appending(path: "report-\(cycle).json")
            model.issue = cycle == 0 ? .timeout : .report
            try model.export(to: url)
            let saved = try XCTUnwrap(model.notice)
            model.guideEntry = .socks
            XCTAssertFalse(model.copyAddress("unrelated", to: testBoard))
            XCTAssertEqual(model.notice, saved, "An invalid copy cannot clear an unrelated confirmation")
            if cycle == 0 {
                XCTAssertEqual(model.issue, .timeout)
                XCTAssertEqual(model.message, LocalIssue.timeout.help + "\n" + saved)
                // The combined notice must fit the narrow detail pane.
                let bar = NSHostingController(
                    rootView: MessageBar(client: model).dynamicTypeSize(.accessibility1))
                let fit = bar.sizeThatFits(in: CGSize(width: 430, height: 160))
                XCTAssertGreaterThan(fit.height, 20)
                XCTAssertLessThanOrEqual(fit.width, 430)
                XCTAssertLessThanOrEqual(fit.height, 160)
            } else {
                XCTAssertNil(model.issue)
                XCTAssertEqual(model.message, saved)
            }
            XCTAssertThrowsError(try model.export(to: url))
            model.issue = .report
            XCTAssertNil(model.notice)
            XCTAssertEqual(model.message, LocalIssue.report.help)
            model.issue = nil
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
            XCTAssertTrue(model.copyAddress(http, to: testBoard))
            model.guide = true
            XCTAssertTrue(model.canShowActivity)
            XCTAssertFalse(model.canExportSummary)
            if cycle == 0 { model.toggleProxy() } else { await model.shutdown() }
            try await until { model.phase == .stopped }
            XCTAssertFalse(model.guide)
            XCTAssertEqual(model.trafficCheck.phase, .ready)
            XCTAssertNil(model.trafficCheck.entry)
            XCTAssertTrue(model.canExportSummary)
            model.showChecks = true
            XCTAssertFalse(model.canShowActivity)
            XCTAssertFalse(model.canExportSummary)
            model.showChecks = false
            XCTAssertNil(model.listeners)
            XCTAssertEqual(model.guideEntry, .socks)
            XCTAssertNil(model.guideCopy)
            XCTAssertNil(model.notice)
            XCTAssertTrue(model.finalSample)
            XCTAssertNil(model.issue)
            for port in ports { XCTAssertEqual(try freePort(port), port) }
        }
    }

    #if DEBUG
        func testStoppedChildCannotHoldQuitOrTheListener() async throws {
            let fixture = try LocalFixture()
            let candidate = try await fixture.library.prepare(.yaml(fixture.yaml))
            defer { fixture.library.discard(candidate) }
            let session = ClientSession(core: fixture.core)
            var port: UInt16?
            var result: LocalIssue?
            try session.start(in: candidate.checked, document: candidate.document) { event in
                if case .listening(let addresses, _) = event { port = Ports(addresses).socks }
            } onEnd: {
                result = $0
            }
            try await until { port != nil || result != nil }
            let pid = try XCTUnwrap(session.testChildID)
            guard pid > 1 else { throw LocalIssue.missing }
            XCTAssertEqual(Darwin.kill(pid, SIGSTOP), 0)
            session.requestStop()
            do {
                try await until { session.testChildID == nil }
            } catch {
                if session.testChildID == pid { Darwin.kill(pid, SIGKILL) }
                await session.stop()
                throw error
            }
            XCTAssertEqual(result, .interrupted)
            let address = try XCTUnwrap(port)
            XCTAssertEqual(try freePort(address), address)
        }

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

extension ClientTests {
    func testMissingAndDamagedIndexNeedExplicitRecovery() async throws {
        let f = try LocalFixture()
        let library = f.library
        let first = try await library.prepare(.yaml(f.yaml))
        let saved = try library.save(first, name: "Original", in: Catalog())
        let profile = try XCTUnwrap(saved.selected)
        let bytes = try Data(contentsOf: library.client(for: profile))
        let index = library.root.appending(path: "profiles.json")
        let backup = library.root.appending(path: "profiles.backup.json")
        let validBackup = try Data(contentsOf: backup)
        try Data("interrupted".utf8).write(to: index)
        let model = ClientModel(library: library)
        XCTAssertFalse(model.canManage)
        XCTAssertTrue(model.canImport)
        let before = try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted()
        model.beginImport()
        model.prepare(.yaml(f.yaml))
        try await until { !model.busy }
        let candidate = try XCTUnwrap(model.candidate)
        XCTAssertFalse(candidate.checked.path.hasPrefix(library.root.path))
        XCTAssertFalse(model.save(name: "Disallowed"))
        XCTAssertTrue(model.useOnce())
        model.endImport()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertNil(model.issue)
        XCTAssertTrue(model.usingOnce)
        await stop(model)
        XCTAssertFalse(FileManager.default.fileExists(atPath: candidate.checked.path))
        XCTAssertTrue(try Data(contentsOf: index) == Data("interrupted".utf8))
        XCTAssertTrue(try Data(contentsOf: backup) == validBackup)
        XCTAssertTrue(try Data(contentsOf: library.client(for: profile)) == bytes)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted(), before)
        model.practice()
        try await until { !model.busy }
        XCTAssertNotNil(model.notice)
        XCTAssertEqual(model.practiceChecks.count, 19)
        XCTAssertEqual(model.libraryWarning, .library)
        XCTAssertFalse(model.canManage)
        XCTAssertEqual(try Data(contentsOf: backup), validBackup)
        model.repair(fromBackup: true)
        XCTAssertTrue(model.canManage)
        XCTAssertNil(model.catalog.selected)
        XCTAssertEqual(model.catalog.profiles, saved.profiles)
        XCTAssertTrue(model.recovery.isEmpty)
        let names = try FileManager.default.contentsOfDirectory(atPath: library.root.path)
        XCTAssertTrue(names.contains { $0.hasPrefix("profiles.damaged-") })
        try FileManager.default.removeItem(at: index)
        try FileManager.default.removeItem(at: backup)
        let missing = ClientModel(library: library)
        XCTAssertFalse(missing.libraryReady)
        XCTAssertEqual(missing.libraryWarning, .missingIndex)
        XCTAssertFalse(missing.libraryAccessFailed)
        XCTAssertFalse(library.hasBackup)
        XCTAssertEqual(missing.recovery.map(\.id), [profile.id])
        XCTAssertFalse(FileManager.default.fileExists(atPath: index.path))
        missing.repair(fromBackup: false)
        XCTAssertNil(missing.libraryWarning)
        let orphan = try XCTUnwrap(missing.recovery.first)
        missing.inspect(orphan)
        try await until { !missing.busy }
        XCTAssertNotNil(missing.recoveryPreview)
        XCTAssertTrue(try library.load().profiles.isEmpty)
        missing.register(name: "Recovered")
        try await until { !missing.busy }
        XCTAssertNil(missing.catalog.selected)
        XCTAssertEqual(missing.catalog.profiles.first?.id, profile.id)
        XCTAssertTrue(missing.recovery.isEmpty)
        XCTAssertTrue(try Data(contentsOf: library.client(for: profile)) == bytes)
    }

    func testSaveCanRetryAndAbandonedPreviewCanBeReviewed() async throws {
        let f = try LocalFixture()
        let library = f.library
        let draft = try await library.prepare(.yaml(f.yaml))
        let index = library.root.appending(path: "profiles.json")
        try FileManager.default.createDirectory(at: index, withIntermediateDirectories: false)
        XCTAssertThrowsError(try library.save(draft, name: "Test", in: Catalog()))
        try FileManager.default.removeItem(at: index)
        XCTAssertTrue(try library.discover(in: Catalog()).isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: draft.checked.appending(path: "client.yaml").path))
        let saved = try library.save(draft, name: "Test", in: Catalog())
        XCTAssertEqual(saved.selected?.name, "Test")
        let interrupted = try await library.prepare(.yaml(f.yaml))
        // Simulate an interrupted explicit save, after writing the checked client.
        try interrupted.document.save(to: interrupted.checked.appending(path: "client.yaml"))
        let relaunch = ClientModel(library: library)
        XCTAssertEqual(relaunch.recovery.count, 1)
        let pending = try XCTUnwrap(relaunch.recovery.first)
        XCTAssertTrue(pending.unfinished)
        relaunch.inspect(pending)
        try await until { !relaunch.busy }
        relaunch.cancelRecovery()
        XCTAssertTrue(FileManager.default.fileExists(atPath: pending.file.path))
        relaunch.inspect(pending)
        try await until { !relaunch.busy }
        relaunch.register(name: "Unfinished")
        try await until { !relaunch.busy }
        XCTAssertEqual(relaunch.catalog.profiles.count, 2)
        XCTAssertEqual(relaunch.catalog.selectedID, saved.selectedID)
        XCTAssertTrue(relaunch.recovery.isEmpty)
        XCTAssertEqual(try library.load(), relaunch.catalog)
    }

    func testLastReplyOutlivesUnsuccessfulRevisionsAndArchiving() async throws {
        let f = try LocalFixture()
        let model = ClientModel(library: f.library)
        model.prepare(.yaml(f.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Home"))
        let original = try XCTUnwrap(model.catalog.selected)
        let source = f.library.client(for: original)
        let bytes = try Data(contentsOf: source)
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        let report = try XCTUnwrap(model.report)
        XCTAssertNil(model.catalog.lastSuccessful)
        XCTAssertNotNil(model.catalog.selected?.lastStarted)
        // Supply a controlled observation, independent of any external peer.
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let raw = try encoder.encode(report)
        var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: raw) as? [String: Any])
        fields["activity"] = ["tcp_first_reply": ["sequence": 3, "age_ms": 1000]]
        let reply = try JSONDecoder.maverick.decode(
            Report.self, from: JSONSerialization.data(withJSONObject: fields))
        let sample = Date.now
        func state(_ observation: Report, age: TimeInterval, delay: TimeInterval = 0) -> SessionSummary {
            let now = sample.addingTimeInterval(age)
            return SessionSummary(
                report: observation, sample: sample, read: now.addingTimeInterval(-delay), now: now)
        }
        XCTAssertFalse(state(reply, age: 12).waitingForFirstApp)
        XCTAssertFalse(state(reply, age: 100).waitingForFirstApp)
        XCTAssertEqual(state(reply, age: 12).tcp.text, "Reply observed 13s ago")
        XCTAssertEqual(state(reply, age: 12).menuLines.first, "TCP · Reply observed 13s ago")
        XCTAssertEqual(state(reply, age: 90).menuLines.first, "TCP · No recent events")
        XCTAssertTrue(state(reply, age: 20, delay: 8).menuLines.isEmpty)
        XCTAssertEqual(state(reply, age: 90).tcp.text, "No recent events")
        XCTAssertEqual(state(reply, age: 20, delay: 8).tcp.text, "Status unavailable")
        XCTAssertFalse(state(reply, age: 90).stale, "Idle data with fresh reads is not a core failure")
        fields["activity"] = [
            "tcp_first_reply": ["sequence": 1, "age_ms": 1000],
            "tcp_failed": ["sequence": 2, "age_ms": 100],
            "udp_first_reply": ["sequence": 3, "age_ms": 20],
        ]
        let mixed = try JSONDecoder.maverick.decode(
            Report.self, from: JSONSerialization.data(withJSONObject: fields))
        let snapshot = state(mixed, age: 10)
        XCTAssertTrue(snapshot.tcp.warning)
        XCTAssertFalse(snapshot.udp.warning)
        XCTAssertEqual(snapshot.latestFailure?.sequence, 2)
        XCTAssertFalse(state(mixed, age: 150).tcp.warning)
        model.rememberReply(reply, final: false)
        await stop(model)
        XCTAssertEqual(model.catalog.lastSuccessful?.id, original.id)
        for number in 2...3 {
            let old = try XCTUnwrap(model.catalog.selected)
            model.beginImport(updating: old, ports: true)
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertNotNil(model.preview)
            let port = try freePort()
            model.prepare(.ports(old, Ports(socks: port, http: 0, dns: nil)))
            try await until { !model.busy }
            let staged = try XCTUnwrap(model.candidate)
            XCTAssertEqual(staged.preview.identity.changes, [.listeners])
            let next = model.catalog.nextName(for: old)
            XCTAssertFalse(model.save(name: next))
            XCTAssertEqual(model.issue, .confirmation)
            XCTAssertTrue(model.save(name: next, confirmedID: staged.id))
            model.endImport()
            fits(ScrollView { Overview(client: model) }, "trial actions", width: 305)
            XCTAssertEqual(model.catalog.selected?.number, number)
            XCTAssertEqual(model.catalog.selected?.group, original.id)
            XCTAssertEqual(model.catalog.sidebar.count, 1)
            XCTAssertTrue(model.catalog.selected?.isTrial == true)
            XCTAssertEqual(model.revisionStatus, "Next start · Trial revision \(number)")
            XCTAssertEqual(model.savedAlternative, "Also saved · Revision 1 · Home")
            model.keepUpdate()
            XCTAssertEqual(model.issue, .confirmation)
            XCTAssertTrue(model.catalog.selected?.isTrial == true)
            let latest = try XCTUnwrap(model.catalog.selected)
            let file = f.library.client(for: latest)
            let available = try Data(contentsOf: file)
            try Data("invalid".utf8).write(to: file)
            model.start()
            try await until { !model.busy }
            XCTAssertEqual(model.phase, .stopped)
            XCTAssertNotNil(model.issue)
            try available.write(to: file)
        }
        let restored = ClientModel(library: f.library)
        XCTAssertEqual(restored.catalog.previous?.number, 2)
        XCTAssertEqual(restored.catalog.lastSuccessful?.id, original.id)
        XCTAssertEqual(restored.catalog.revisions(of: original).map(\.number), [3, 2, 1])
        restored.retain(original)
        restored.archive(original, archived: true)
        XCTAssertTrue(try XCTUnwrap(restored.catalog.lastSuccessful).isRetained)
        restored.select(original)
        try await until { !restored.busy }
        XCTAssertNotEqual(restored.catalog.selectedID, original.id)
        restored.archive(original, archived: false)
        restored.rename(original, to: "Renamed")
        let before = restored.catalog
        restored.move(original, by: 1)
        XCTAssertEqual(restored.catalog, before, "Only one family is visible")
        XCTAssertEqual(restored.catalog.revisions(of: original).last?.name, "Renamed")
        restored.select(restored.catalog.lastSuccessful)
        XCTAssertEqual(restored.issue, .confirmation)
        XCTAssertNotEqual(restored.catalog.selectedID, original.id)
        restored.select(restored.catalog.lastSuccessful, confirmed: true)
        try await until { !restored.busy }
        XCTAssertEqual(restored.catalog.selectedID, original.id)
        XCTAssertTrue(try Data(contentsOf: source) == bytes)
    }

    private func stop(_ model: ClientModel) async {
        model.stop()
        do { try await until { model.phase == .stopped } } catch { XCTFail("Proxy did not stop") }
    }

    func testLinkPreviewAndVersionMismatch() async throws {
        let f = try LocalFixture()
        let link = try Data(contentsOf: f.folder.appending(path: "link"))
        let requirements = try await f.core.linkRequirements(link)
        XCTAssertFalse(requirements.outer || requirements.origin)
        let different = CoreProgram(executable: f.core.executable, version: "unrelated")
        do {
            _ = try await different.preview(f.yaml)
            XCTFail("A mismatched core returned a usable profile")
        } catch { XCTAssertEqual(error as? LocalIssue, .incompatible) }
    }
}

extension ClientTests {
    func testInterruptedMoveListsOneRecoverableCopy() async throws {
        let f = try LocalFixture()
        let library = f.library
        let interrupted = try await library.prepare(.yaml(f.yaml))
        try interrupted.document.save(to: interrupted.checked.appending(path: "client.yaml"))
        let preview = try XCTUnwrap(library.discover(in: Catalog()).first)
        let installed = library.root.appending(path: preview.id.uuidString)
        try FileManager.default.moveItem(at: preview.file.deletingLastPathComponent(), to: installed)
        let candidates = try library.discover(in: Catalog())
        XCTAssertEqual(candidates.count, 1)
        XCTAssertFalse(try XCTUnwrap(candidates.first).unfinished)
        XCTAssertTrue(FileManager.default.fileExists(atPath: installed.appending(path: "client.yaml").path))
    }

    func testOldIndexLoadsWithoutWritingAndSurvivesRollback() async throws {
        let f = try LocalFixture()
        let library = f.library
        let previous = try await library.prepare(.yaml(f.yaml))
        let catalog = try library.save(previous, name: "Original", in: Catalog())
        let original = try XCTUnwrap(catalog.selected)
        let root = library.root
        let index = root.appending(path: "profiles.json")
        let oldData = try JSONSerialization.data(withJSONObject: [
            "selectedID": original.id.uuidString,
            "profiles": [
                ["id": original.id.uuidString, "name": "Original", "imported": 1000, "source": "yaml"]
            ],
        ])
        try oldData.write(to: index)
        let migrated = ClientModel(library: library)
        XCTAssertEqual(migrated.catalog.selected?.number, 1)
        XCTAssertNil(migrated.catalog.lastSuccessful)
        XCTAssertEqual(migrated.phase, .stopped)
        XCTAssertEqual(try Data(contentsOf: index), oldData)
        migrated.retain(original)
        migrated.rename(original, to: "Renamed")
        struct PreviousProfile: Decodable {
            enum Source: String, Decodable { case yaml, portable }
            let id: UUID
            let name: String
            let imported: Date
            let source: Source
        }
        struct PreviousIndex: Decodable {
            let profiles: [PreviousProfile]
            let selectedID: UUID?
            let previousID: UUID?
        }
        let previousIndex = try JSONDecoder().decode(PreviousIndex.self, from: Data(contentsOf: index))
        XCTAssertEqual(previousIndex.selectedID, original.id)
        XCTAssertEqual(previousIndex.profiles.first?.name, "Renamed")
    }
}

extension ClientTests {
    func testLocalDeliveryAndActivityChecksStayIndependent() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Practice"))
        model.start()
        try await until { model.phase == .running || model.issue != nil }
        let initial = try XCTUnwrap(model.report)
        await stop(model)

        // Change only the synthetic observations, keeping the real schema.
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let raw = try encoder.encode(initial)
        try verifyDiagnostics(raw)
        func reading(
            _ events: [String: Int], delivered: Int = 0, targets: Int = 0, active: Int = 0, drops: Int = 0,
            local: [String: Any] = [:]
        ) throws -> Report
        {
            var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: raw) as? [String: Any])
            fields["activity"] = events.mapValues { ["sequence": $0, "age_ms": 100] }
            var stats = try XCTUnwrap(fields["local"] as? [String: Any])
            for (field, value) in local { stats[field] = value }
            // Model a core without listener-specific handshake recovery.
            for key in ["socks_tcp", "http_tcp"] {
                var listener = try XCTUnwrap(stats[key] as? [String: Any])
                listener["handshake_recovery_pending"] = nil
                listener["latest_request_state"] = nil
                listener["newest_local_write_error_request"] = nil
                stats[key] = listener
            }
            fields["local"] = stats
            if events["dns_reply"] != nil {
                var policy = try XCTUnwrap(fields["configured"] as? [String: Any])
                policy["local_dns_relay"] = true
                fields["configured"] = policy
            }
            var udp = try XCTUnwrap(fields["udp"] as? [String: Any])
            udp["delivered_to_socket"] = delivered
            udp["target_replies"] = targets
            udp["reply_oversize"] = drops
            fields["udp"] = udp
            var tcp = try XCTUnwrap(fields["tcp"] as? [String: Any])
            tcp["active_relays"] = active
            fields["tcp"] = tcp
            return try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: fields))
        }
        let now = Date.now
        func summary(_ report: Report, age: TimeInterval = 0) -> SessionSummary {
            SessionSummary(report: report, sample: now.addingTimeInterval(-age), read: now, now: now)
        }

        func check(_ from: Report, _ to: Report) throws -> ActivityCheck {
            try XCTUnwrap(ActivityCheck.compare(from, to, for: .socks))
        }
        XCTAssertEqual(try check(initial, initial).tcp, .waiting)
        let dns = try reading(["dns_reply": 1], local: ["dns_requests": 1, "dns_replies": 1])
        XCTAssertEqual(try check(initial, dns).tcp, .waiting)
        XCTAssertNil(try check(initial, dns).udp)
        XCTAssertNil(dns.latestReply)
        XCTAssertFalse(summary(dns).supportsPreference)
        let local: [String: Any] = ["socks_accepted": 2, "socks_invalid": 1, "last_failure": "socks_request"]
        let warning = try reading(
            ["udp_first_reply": 1, "udp_first_delivery": 2, "local_failed": 3], delivered: 1, targets: 1, local: local)
        let result = try check(initial, warning)
        XCTAssertTrue(result.sawHandshakeIssue)
        XCTAssertEqual(result.tcp, .contact)
        XCTAssertEqual(result.udp, .sent)
        XCTAssertEqual(summary(warning).failureLabel, "Local handshake issue · just now")
        XCTAssertFalse(summary(warning).supportsPreference)
        let after = try reading(
            ["local_failed": 1, "udp_first_reply": 2, "udp_first_delivery": 3], delivered: 1, targets: 1, local: local)
        // An older UDP association can make its first delivery after the
        // failed handshake. It does not prove a new connection succeeded.
        XCTAssertEqual(summary(after).failureLabel, "Local handshake issue · just now")
        XCTAssertEqual(summary(after).currentLocalIssue, .socks)
        XCTAssertFalse(summary(after).supportsPreference)
        let otherListener = try reading(
            ["local_failed": 1, "tcp_first_reply": 2],
            local: ["http_accepted": 1, "http_invalid": 1, "last_failure": "http_request"])
        XCTAssertEqual(summary(otherListener).currentLocalIssue, .http)
        XCTAssertFalse(summary(otherListener).supportsPreference)
        XCTAssertEqual(try check(initial, reading(["udp_admitted": 1])).udp, .admitted)
        let earlier = try reading(["udp_first_delivery": 2, "udp_first_reply": 1], delivered: 1, targets: 1)
        let later = try reading(["udp_first_delivery": 2, "udp_first_reply": 3], delivered: 1, targets: 2)
        XCTAssertEqual(try check(initial, earlier).udp, .sent)
        XCTAssertTrue(summary(earlier).udp.text.hasPrefix("Sent locally"))
        XCTAssertTrue(summary(earlier).udp.detail?.contains("your app") == true)
        // Later sends on the same association do not generate another first reply.
        let ongoing = try reading(["udp_first_delivery": 2, "udp_first_reply": 1], delivered: 96, targets: 96)
        XCTAssertEqual(try check(earlier, ongoing).udp, .sent)
        let http = try XCTUnwrap(ActivityCheck.compare(earlier, ongoing, for: .http))
        XCTAssertEqual(http.tcp, .waiting)
        XCTAssertNil(http.udp)
        XCTAssertTrue(http.otherTraffic)
        XCTAssertEqual(ongoing.latestReply?.sequence, earlier.latestReply?.sequence)
        XCTAssertEqual(summary(earlier, age: 100).udp.text, "1 reply sent locally this run")
        XCTAssertEqual(summary(ongoing).udp.text, "96 replies sent locally this run")
        XCTAssertEqual(summary(ongoing, age: 100).menuLines.last, "UDP · 96 replies sent locally this run")
        let staleUDP = SessionSummary(report: ongoing, sample: now, read: now, now: now.addingTimeInterval(8))
        XCTAssertEqual(staleUDP.udp.text, "Status unavailable")
        XCTAssertTrue(staleUDP.menuLines.isEmpty)
        var tcpOnly = try XCTUnwrap(JSONSerialization.jsonObject(with: raw) as? [String: Any])
        var policy = try XCTUnwrap(tcpOnly["configured"] as? [String: Any])
        policy["tcp_preference"] = "websocket"
        policy["udp_allowed"] = "none"
        tcpOnly["configured"] = policy
        let restricted = try JSONDecoder.maverick.decode(
            Report.self, from: JSONSerialization.data(withJSONObject: tcpOnly))
        XCTAssertEqual(summary(initial).udp.text, "No datagrams yet")
        XCTAssertEqual(summary(restricted).udp.text, "Unavailable for this profile")
        XCTAssertTrue(summary(restricted).menuLines.contains("UDP · Unavailable for this profile"))
        let staleRestricted = SessionSummary(report: restricted, sample: now, read: now, now: now.addingTimeInterval(8))
        XCTAssertEqual(staleRestricted.udp.text, "Status unavailable")
        XCTAssertTrue(staleRestricted.menuLines.isEmpty)
        let dropped = try reading(["udp_first_reply": 1], targets: 1, drops: 1)
        XCTAssertEqual(try check(initial, dropped).udp, .dropped)
        XCTAssertEqual(summary(dropped, age: 100).udp.text, "0 replies sent locally this run")
        let partial = try reading(["udp_first_delivery": 2], delivered: 1, targets: 2, drops: 1)
        XCTAssertEqual(try check(initial, partial).udp, .mixed)
        XCTAssertEqual(try check(dropped, partial).udp, .sent)
        XCTAssertEqual(try check(earlier, later).udp, .target)
        XCTAssertEqual(later.latestReply?.sequence, 2)
        XCTAssertTrue(summary(later).udp.text.hasPrefix("Reply at proxy"))
        XCTAssertNil(ActivityCheck.compare(later, initial, for: .socks))
        // Older reports cannot attach a time to a cumulative socket count.
        let old = try reading(["udp_first_reply": 3], delivered: 1, targets: 2)
        XCTAssertNil(old.latestReply)
        let revived = try reading(["tcp_failed": 4, "tcp_first_reply": 5], active: 1)
        // Aggregate TCP events alone never confirm this listener.
        XCTAssertEqual(try check(initial, revived).tcp, .waiting)
        XCTAssertEqual(summary(revived).failureLabel, "Earlier failure · just now")
        XCTAssertTrue(summary(revived).supportsPreference)
        let latestFailed = try reading(["tcp_first_reply": 3, "tcp_failed": 4])
        XCTAssertFalse(summary(latestFailed, age: 100).supportsPreference)
        XCTAssertFalse(summary(revived).tcp.warning)
        XCTAssertNil(summary(revived, age: 100).failureLabel)
        XCTAssertEqual(summary(revived, age: 100).tcp.text, "1 active connection")
        XCTAssertTrue(SessionSummary(report: revived, sample: now, read: now, now: now.addingTimeInterval(-5)).stale)
        let both = try reading(["udp_first_delivery": 2, "tcp_first_reply": 5], delivered: 1)
        XCTAssertEqual(try check(initial, both).udp, .sent)
        XCTAssertNil(try check(earlier, both).udp)
        try verifyListenerChecks(initial, withTraffic: both)
        try verifyRelayEndings(initial, raw: raw)

        // Simulate an unavailable index using only the generated library.
        let index = fixture.library.root.appending(path: "profiles.json")
        let original = try Data(contentsOf: index)
        let stale = ClientModel(library: fixture.library)
        try Data().write(to: index)
        model.rememberReply(both, final: false)
        XCTAssertTrue(model.replySaveFailed)
        XCTAssertNil(model.catalog.selected?.lastReply)
        try original.write(to: index)
        model.rememberReply(both, final: false)
        XCTAssertNil(model.catalog.selected?.lastReply, "No continuous disk retries")
        model.rememberReply(both, final: true)
        XCTAssertFalse(model.replySaveFailed)
        let saved = try XCTUnwrap(fixture.library.load().selected)
        XCTAssertNotNil(saved.lastTCPReply)
        XCTAssertNotNil(saved.lastUDPDelivery)
        XCTAssertEqual(saved.lastReply, saved.lastTCPReply)
        XCTAssertTrue(model.notice?.contains("saved on stop") == true)

        // A late history write must keep the restored list and its backup.
        let backup = fixture.library.root.appending(path: "profiles.backup.json")
        let latest = try Data(contentsOf: index)
        let previous = try Data(contentsOf: backup)
        stale.rememberReply(both, final: false)
        stale.rememberReply(both, final: true)
        XCTAssertTrue(stale.replySaveFailed)
        XCTAssertEqual(stale.issue, .libraryChanged)
        stale.discover()
        XCTAssertTrue(stale.replySaveFailed, "Reloading cannot save an earlier reply")
        XCTAssertTrue(try Data(contentsOf: index) == latest)
        XCTAssertTrue(try Data(contentsOf: backup) == previous)

        // Reopen with a real previous reply record but no current run.
        let reopened = ClientModel(library: fixture.library)
        XCTAssertFalse(reopened.canPrefer)
        reopened.issue = .addressInUse
        reopened.keepUpdate()
        XCTAssertEqual(reopened.issue, .addressInUse)
        XCTAssertNotEqual(reopened.catalog.selected?.preferred, true)
        reopened.start()
        try await until { reopened.phase == .running || reopened.issue != nil }
        XCTAssertFalse(reopened.canPrefer)
        await stop(reopened)
        XCTAssertFalse(reopened.canPrefer)

        let indexBytes = try Data(contentsOf: index)
        try Data().write(to: index)
        reopened.rememberReply(both, final: true)
        XCTAssertTrue(reopened.replySaveFailed)
        try indexBytes.write(to: index)
        reopened.beginImport()
        reopened.prepare(.yaml(fixture.yaml))
        try await until { !reopened.busy }
        XCTAssertTrue(reopened.save(name: "Different revision"))
        reopened.endImport()
        XCTAssertFalse(reopened.replySaveFailed)
        reopened.rememberReply(both, final: false)
        reopened.select(saved)
        try await until { !reopened.busy }
        XCTAssertTrue(reopened.replySaveFailed, "A different save cannot repair this revision")
        reopened.beginImport()
        reopened.prepare(.yaml(fixture.yaml))
        try await until { !reopened.busy }
        XCTAssertTrue(reopened.useOnce())
        reopened.endImport()
        XCTAssertFalse(reopened.replySaveFailed)
        await stop(reopened)
        XCTAssertTrue(reopened.replySaveFailed)
    }

    private func verifyRelayEndings(_ initial: Report, raw: Data) throws {
        let sample = Date.now
        func summary(_ report: Report) -> SessionSummary {
            SessionSummary(report: report, sample: sample, read: sample, now: sample)
        }
        func reading(
            _ event: String?, replied: Bool, retry: Bool = false, otherReply: Bool = false,
            overlapping: Bool = false
        ) throws -> Report {
            var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: raw) as? [String: Any])
            var local = try XCTUnwrap(fields["local"] as? [String: Any])
            var socks = try XCTUnwrap(local["socks_tcp"] as? [String: Any])
            socks["latest_request_state"] = nil
            socks["newest_local_write_error_request"] = nil
            socks["handshake_recovery_pending"] = nil
            var tcp = try XCTUnwrap(fields["tcp"] as? [String: Any])
            var events: [String: Int] = ["tcp_admitted": 1]
            if replied { events["tcp_first_reply"] = 2 }
            if retry || otherReply || overlapping { events["tcp_first_reply"] = 4 }
            // In overlapping runs #3 replied before #2 broke. The later
            // reply came from #1 or HTTP, unless #4 has since replied.
            let broken = overlapping ? 2 : 1
            let priorReplies = overlapping ? (otherReply ? 1 : 2) : (replied ? 1 : 0)
            let replies = priorReplies + (retry ? 1 : 0)
            let count = (overlapping ? 3 : 1) + (retry ? 1 : 0)
            socks["requests"] = count
            socks["admitted"] = count
            socks["newest_admitted_request"] = count
            socks["flows_with_reply"] = replies
            socks["newest_replied_request"] = retry || overlapping ? count : replies
            if otherReply {
                var http = try XCTUnwrap(local["http_tcp"] as? [String: Any])
                for key in ["requests", "admitted", "newest_admitted_request", "flows_with_reply", "newest_replied_request"] {
                    http[key] = 1
                }
                local["http_tcp"] = http
            }
            tcp["requests"] = count + (otherReply ? 1 : 0)
            tcp["flows_with_reply"] = replies + (otherReply ? 1 : 0)
            if let event {
                let ends = [
                    "graceful": count - 1, "reset": event == "tcp_reset" ? 1 : 0,
                    "interrupted": event == "tcp_interrupted" ? 1 : 0, "idle_timeouts": 0,
                    "cancelled": 0, "failures_after_reply": replied ? 1 : 0,
                ]
                events[event] = 3
                socks["newest_interrupted_request"] = broken
                socks["unresolved_failure_request"] = retry ? 0 : broken
                socks["relay_ends"] = ends
                tcp["relay_ends"] = ends
            } else {
                socks["newest_interrupted_request"] = nil
                socks["unresolved_failure_request"] = nil
                socks["relay_ends"] = nil
                tcp["relay_ends"] = nil
            }
            fields["activity"] = events.mapValues { ["sequence": $0, "age_ms": 100] }
            local["socks_tcp"] = socks
            fields["local"] = local
            fields["tcp"] = tcp
            return try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: fields))
        }

        let legacy = try reading(nil, replied: true)
        XCTAssertNil(legacy.tcp.relayEnds)
        XCTAssertNil(legacy.local.socksTcp?.relayEnds)
        XCTAssertNil(legacy.local.socksTcp?.unresolvedFailureRequest)
        XCTAssertFalse(summary(legacy).tcp.warning)
        for event in ["tcp_interrupted", "tcp_reset"] {
            let interrupted = try reading(event, replied: false)
            XCTAssertEqual(ActivityCheck.compare(initial, interrupted, for: .socks)?.tcp, .interrupted)
            let broken = try reading(event, replied: true)
            XCTAssertEqual(broken.tcp.relayEnds?.failuresAfterReply, 1)
            XCTAssertEqual(broken.activity.lastSequence, 3)
            XCTAssertEqual(broken.latestReply?.sequence, 2)
            XCTAssertEqual(HistoryItem.recent(broken).first?.warning, true)
            XCTAssertTrue(summary(broken).tcp.warning)
            XCTAssertFalse(summary(broken).supportsPreference)
            let interruptedReply = try XCTUnwrap(ActivityCheck.compare(initial, broken, for: .socks))
            XCTAssertEqual(interruptedReply.tcp, .mixed)
            XCTAssertTrue(interruptedReply.sawInterruption)
            XCTAssertNil(interruptedReply.mixedOpenFailure)
            XCTAssertEqual(ActivityCheck.compare(legacy, broken, for: .socks)?.sawInterruption, false)
            XCTAssertEqual(ActivityCheck.compare(initial, broken, for: .http)?.tcp, .waiting)
            XCTAssertEqual(ActivityCheck.compare(legacy, broken, for: .socks)?.tcp, .waiting)
            let other = try reading(event, replied: true, otherReply: true)
            XCTAssertFalse(summary(other).supportsPreference)
            XCTAssertTrue(summary(other).tcp.warning)
            XCTAssertEqual(summary(other).failureLabel, "Check SOCKS5")
            XCTAssertEqual(summary(other).menuLines.last, "Check SOCKS5")
            let recovered = try reading(event, replied: true, retry: true)
            XCTAssertTrue(summary(recovered).supportsPreference)
            XCTAssertEqual(ActivityCheck.compare(broken, recovered, for: .socks)?.tcp, .replied)
            XCTAssertFalse(summary(recovered).tcp.warning)
            for otherReply in [false, true] {
                let late = try reading(event, replied: false, otherReply: otherReply, overlapping: true)
                XCTAssertEqual(summary(late).waitingForReplyAfterFailure, ["SOCKS5"])
                XCTAssertFalse(summary(late).supportsPreference)
                XCTAssertTrue(summary(late).tcp.warning)
            }
            let fresh = try reading(event, replied: false, retry: true, overlapping: true)
            XCTAssertTrue(summary(fresh).supportsPreference)
            XCTAssertFalse(summary(fresh).tcp.warning)
        }
    }

    private func verifyDiagnostics(_ initial: Data) throws {
        var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: initial) as? [String: Any])
        var udp = try XCTUnwrap(fields["udp"] as? [String: Any])
        func observation() throws -> Report {
            try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: fields))
        }
        udp["queue_full"] = 6
        udp["session_queue_full"] = 1
        udp["ingress_queue_full"] = 5
        udp["ingress_slots_full"] = nil
        udp["ingress_bytes_full"] = nil
        fields["udp"] = udp
        let legacy = try observation()
        XCTAssertEqual(legacy.udp.ingressQueueFull, 5)
        XCTAssertNil(legacy.udp.ingressSlotsFull)
        XCTAssertNil(legacy.udp.ingressBytesFull)
        udp["ingress_slots_full"] = 2
        udp["ingress_bytes_full"] = 3
        fields["udp"] = udp
        let current = try observation()
        XCTAssertFalse(current.sameActivity(as: legacy))
        XCTAssertEqual(current.udp.ingressSlotsFull, 2)
        XCTAssertEqual(current.udp.ingressBytesFull, 3)
        XCTAssertEqual(current.udp.sessionQueueFull, 1)
        XCTAssertNil(current.latestReply)

        fields["activity"] = ["tcp_failed": ["sequence": 1, "age_ms": 0]]
        var tcp = try XCTUnwrap(fields["tcp"] as? [String: Any])
        tcp["requests"] = 1
        tcp["open_failures"] = 1
        for issue in [OpenIssue.proxyTimeout, .handshakeTimeout, .targetTimeout, .network,
            .handshake, .localCapacity, .remoteCapacity, .tls, .targetConnect]
        {
            tcp["last_failure"] = issue.rawValue
            fields["tcp"] = tcp
            let report = try observation()
            let now = Date.now
            let summary = SessionSummary(report: report, sample: now, read: now, now: now)
            XCTAssertTrue(summary.tcp.warning)
            XCTAssertEqual(summary.tcp.detail, issue.help)
            XCTAssertEqual(HistoryItem.recent(report).first?.detail, issue.help)
            XCTAssertFalse(issue.help.contains("credential"))
            XCTAssertFalse(summary.supportsPreference)
        }
        XCTAssertTrue(OpenIssue.localCapacity.help.contains("Mac"))
        XCTAssertTrue(OpenIssue.remoteCapacity.help.contains("server"))
        XCTAssertTrue(OpenIssue.proxyTimeout.help.contains("busy"))
        XCTAssertTrue(OpenIssue.handshakeTimeout.help.contains("busy"))
        XCTAssertTrue(OpenIssue.tls.help.contains("certificate name"))
    }

    private func verifyListenerChecks(_ initial: Report, withTraffic base: Report) throws {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let raw = try XCTUnwrap(JSONSerialization.jsonObject(with: encoder.encode(base)) as? [String: Any])
        func reading(
            _ fields: [String: Any], http: Bool = false, local: [String: Int] = [:],
            legacy: Bool = false, both: Bool = false
        ) throws -> Report
        {
            var report = raw
            var stats = try XCTUnwrap(report["local"] as? [String: Any])
            for (field, value) in local { stats[field] = value }
            let key = http ? "http_tcp" : "socks_tcp"
            var tcp = try XCTUnwrap(stats[key] as? [String: Any])
            // Earlier cores had only the highest request numbers.
            tcp["unresolved_failure_request"] = nil
            for (field, value) in fields { tcp[field] = value }
            stats[key] = tcp
            if both { stats["http_tcp"] = tcp }
            if fields["newest_failed_request"] != nil {
                report["activity"] = [
                    "tcp_failed": ["sequence": 4, "age_ms": 500],
                    "tcp_first_reply": ["sequence": 5, "age_ms": 100],
                ]
            }
            if legacy {
                stats["socks_tcp"] = nil
                stats["http_tcp"] = nil
            }
            report["local"] = stats
            return try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: report))
        }

        func check(_ sample: Report, from: Report? = nil, for entry: ActivityCheck.Entry = .socks) throws -> ActivityCheck {
            try XCTUnwrap(ActivityCheck.compare(from ?? initial, sample, for: entry))
        }
        func withHandshakeIssue(_ fields: [String: Any], expecting expected: ActivityCheck.TCP) throws {
            for entry in [ActivityCheck.Entry.http, .socks] {
                let key = entry == .http ? "http" : "socks"
                let sample = try reading(
                    fields, http: entry == .http, local: ["\(key)_accepted": 2, "\(key)_invalid": 1])
                let observed = try check(sample, for: entry)
                XCTAssertTrue(observed.sawHandshakeIssue)
                XCTAssertEqual(observed.tcp, expected)
                XCTAssertEqual(observed.udp, entry == .socks ? .sent : nil)
                XCTAssertFalse(try check(sample, from: sample, for: entry).sawHandshakeIssue)
            }
        }
        XCTAssertEqual(try check(reading([:], local: ["socks_accepted": 1])).tcp, .contact)
        XCTAssertTrue(try check(reading([:], local: ["handshake_timeouts": 1])).unassignedFailure)
        XCTAssertTrue(try check(reading([:], local: ["capacity": 1])).unassignedFailure)
        let legacy = try reading([:], local: ["http_accepted": 1], legacy: true)
        XCTAssertEqual(try check(legacy, from: legacy).tcp, .unknown)
        let legacyIssue = try reading([:], local: ["http_accepted": 1, "http_invalid": 1], legacy: true)
        let unknown = try check(legacyIssue, from: legacy, for: .http)
        XCTAssertTrue(unknown.sawHandshakeIssue)
        XCTAssertEqual(unknown.tcp, .unknown)
        XCTAssertNil(ActivityCheck.compare(legacyIssue, legacy, for: .http))

        var first: [String: Any] = ["requests": 1]
        try withHandshakeIssue(first, expecting: .requested)
        let pending = try reading(first)
        XCTAssertEqual(try check(pending).tcp, .requested)
        // A reset during setup is a completed local failure. It must not
        // leave an earlier connection pending in the next app check.
        let reset = try reading(
            [
                "requests": 1, "open_failures": 1, "newest_failed_request": 1,
                "newest_failure_reason": "closed", "unresolved_failure_request": 1,
            ], both: true)
        for entry in [ActivityCheck.Entry.http, .socks] {
            let result = try check(reset, for: entry)
            XCTAssertEqual(result.tcp, .failed(.closed))
            XCTAssertEqual(result.tcp.guidance(finished: true), OpenIssue.closed.help)
            XCTAssertFalse(try check(reset, from: reset, for: entry).priorConnection)
        }
        first["admitted"] = 1
        first["newest_admitted_request"] = 1
        first["active_relays"] = 1
        try withHandshakeIssue(first, expecting: .admitted)
        let admitted = try reading(first)
        XCTAssertEqual(try check(admitted).tcp, .admitted)
        first["newest_replied_request"] = 1
        first["flows_with_reply"] = 1
        try withHandshakeIssue(first, expecting: .replied)
        let answer = try reading(first)
        let served = try check(answer)
        XCTAssertEqual(served.tcp, .replied)
        XCTAssertEqual(served.udp, .sent)
        let late = try check(answer, from: admitted)
        XCTAssertEqual(late.tcp, .waiting)
        XCTAssertTrue(late.priorConnection)
        XCTAssertTrue(try check(answer, from: pending).priorConnection)
        let http = try reading(first, http: true)
        XCTAssertEqual(try check(http, for: .http).tcp, .replied)
        XCTAssertEqual(try check(http).tcp, .waiting)
        XCTAssertTrue(try check(http).otherTraffic)
        XCTAssertEqual(try check(answer, for: .http).tcp, .waiting)
        XCTAssertNil(ActivityCheck.compare(answer, pending, for: .socks))
        let simultaneous = try reading(first, both: true)
        for entry in [ActivityCheck.Entry.http, .socks] {
            let result = try check(simultaneous, for: entry)
            XCTAssertEqual(result.tcp, .replied)
            XCTAssertTrue(result.otherTraffic)
        }

        // A late reply to request one cannot rescue a failed request two.
        first["requests"] = 2
        first["open_failures"] = 1
        first["newest_failed_request"] = 2
        first["newest_failure_reason"] = "tls"
        first["unresolved_failure_request"] = 2
        XCTAssertNil(answer.local.socksTcp?.newestAdmittedPath)
        first["newest_admitted_path"] = "h3_connect"
        first["newest_failure_path"] = "h3_replacement"
        let mixed = try reading(first)
        XCTAssertEqual(mixed.local.socksTcp?.newestAdmittedPath, .connect)
        XCTAssertEqual(mixed.local.socksTcp?.newestFailurePath, .replacement)
        XCTAssertEqual(try check(mixed).tcp, .mixed)
        // The most recent failure across both listeners belongs to HTTP.
        var combined = try XCTUnwrap(JSONSerialization.jsonObject(with: encoder.encode(mixed)) as? [String: Any])
        var local = try XCTUnwrap(combined["local"] as? [String: Any])
        var other = try XCTUnwrap(local["socks_tcp"] as? [String: Any])
        other["newest_failure_reason"] = "target_timeout"
        local["http_tcp"] = other
        local["http_invalid"] = 1
        combined["local"] = local
        var aggregate = try XCTUnwrap(combined["tcp"] as? [String: Any])
        aggregate["last_failure"] = "target_timeout"
        combined["tcp"] = aggregate
        let parallel = try JSONDecoder.maverick.decode(
            Report.self, from: JSONSerialization.data(withJSONObject: combined))
        XCTAssertEqual(try check(parallel).mixedOpenFailure, .tls)
        XCTAssertEqual(try check(parallel, for: .http).mixedOpenFailure, .targetTimeout)
        // Session details can change after the check has finished.
        let start = ContinuousClock.now
        var window = TrafficCheckWindow()
        window.begin(for: .http)
        for i in 0...45 { window.read(initial, at: start + .seconds(i)) }
        window.read(parallel, at: start + .seconds(46))
        window.read(mixed, at: start + .seconds(47))
        let frozen = try XCTUnwrap(window.result)
        XCTAssertTrue(frozen.sawHandshakeIssue)
        XCTAssertEqual(frozen.tcp, .mixed)
        XCTAssertEqual(frozen.mixedOpenFailure, .targetTimeout)
        XCTAssertNil(frozen.udp)
        fits(ScrollView { TrafficCheckResult(result: frozen, entry: .http, finished: true) },
            "completed check details", width: 305)
        XCTAssertNotEqual(OpenIssue.targetTimeout.help, OpenIssue.targetConnect.help)
        XCTAssertNotEqual(OpenIssue.targetTimeout.help, OpenIssue.proxyTimeout.help)
        let lateSummary = SessionSummary(report: mixed, sample: .now, read: .now, now: .now)
        XCTAssertFalse(lateSummary.supportsPreference)
        XCTAssertTrue(lateSummary.tcp.warning)
        XCTAssertEqual(lateSummary.failureLabel, "TCP request failed · just now")
        XCTAssertTrue(lateSummary.menuLines.first?.contains("another request failed") == true)
        XCTAssertEqual(try check(mixed, from: admitted).tcp, .failed(.tls))
        XCTAssertEqual(try check(mixed, for: .http).tcp, .waiting)
        first["requests"] = 3
        first["admitted"] = 2
        first["newest_admitted_request"] = 3
        first["newest_replied_request"] = 3
        first["flows_with_reply"] = 2
        first["unresolved_failure_request"] = 0
        first["newest_admitted_path"] = "h2_cooldown"
        let recovered = try reading(first)
        XCTAssertEqual(recovered.local.socksTcp?.newestAdmittedPath, .cooldown)
        XCTAssertEqual(recovered.local.socksTcp?.newestFailurePath, .replacement)
        XCTAssertEqual(try check(recovered, from: mixed).tcp, .replied)
        let separate = try check(reading(first, local: ["socks_invalid": 1]), from: mixed)
        XCTAssertTrue(separate.sawHandshakeIssue)
        XCTAssertEqual(separate.tcp, .replied)
        XCTAssertNil(separate.mixedOpenFailure, "An old TLS failure cannot explain a local handshake issue")
        XCTAssertTrue(SessionSummary(report: recovered, sample: .now, read: .now, now: .now).supportsPreference)
        try verifyEarlierRecovery(recovered)
        verifyCheckEnd(initial: initial, reply: answer)
    }

    private func verifyEarlierRecovery(_ recovered: Report) throws {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: encoder.encode(recovered)) as? [String: Any])
        var local = try XCTUnwrap(fields["local"] as? [String: Any])
        var tcp = try XCTUnwrap(fields["tcp"] as? [String: Any])
        var socks = try XCTUnwrap(local["socks_tcp"] as? [String: Any])
        var http = try XCTUnwrap(local["http_tcp"] as? [String: Any])
        socks["newest_failure_path"] = nil
        socks["newest_admitted_path"] = nil
        tcp["requests"] = 3
        tcp["open_failures"] = 1
        tcp["flows_with_reply"] = 2
        var events = ["tcp_requested": 3, "tcp_failed": 4, "tcp_first_reply": 6]
        func eligible(grouped: Bool = true) throws -> Bool {
            local["socks_tcp"] = grouped ? socks : nil
            local["http_tcp"] = grouped ? http : nil
            fields["local"] = local
            fields["tcp"] = tcp
            fields["activity"] = events.mapValues { ["sequence": $0, "age_ms": 100] }
            let report = try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: fields))
            return SessionSummary(report: report, sample: .now, read: .now, now: .now).supportsPreference
        }
        // The 1.14 core can tell whether #3 replied after #2 failed.
        XCTAssertTrue(try eligible())
        socks["unresolved_failure_request"] = 2
        XCTAssertFalse(try eligible())
        // The 1.12 core has only the highest outcome numbers. A late
        // reply from #1 and an earlier reply from #3 are ambiguous.
        for key in ["unresolved_failure_request", "newest_interrupted_request", "relay_ends"] {
            socks[key] = nil
            http[key] = nil
        }
        tcp["relay_ends"] = nil
        XCTAssertFalse(try eligible())
        events["tcp_requested"] = 5
        XCTAssertTrue(try eligible(), "The last request began after failure and received a reply")
        XCTAssertFalse(try eligible(grouped: false), "Combined totals cannot establish recovery")
        events["tcp_requested"] = 3
        tcp["flows_with_reply"] = 1
        socks["flows_with_reply"] = 1
        XCTAssertTrue(try eligible(), "The only TCP reply came from #3 after #2 failed")
        events["tcp_requested"] = 1
        events["tcp_first_reply"] = 2
        events["udp_first_delivery"] = 7
        XCTAssertFalse(try eligible(), "A later UDP send cannot repair an earlier TCP failure")
        events["tcp_requested"] = 5
        events["tcp_first_reply"] = 6
        for key in ["requests", "admitted", "newest_admitted_request", "flows_with_reply", "newest_replied_request"] {
            http[key] = 1
        }
        tcp["requests"] = 4
        tcp["flows_with_reply"] = 2
        XCTAssertFalse(try eligible(), "The later request and reply can both belong to HTTP")
    }

    private func verifyCheckEnd(initial: Report, reply: Report) {
        let start = ContinuousClock.now
        var window = TrafficCheckWindow()
        window.begin(for: .socks)
        for i in 0...45 {
            window.read(initial, at: start + .seconds(i))
        }
        XCTAssertEqual(window.phase, .finishing)
        // A reply to a request in the last fraction of a second arrived
        // after the last periodic poll. It appears only in the final read.
        var missing = window
        missing.read(nil, at: start + .seconds(46))
        XCTAssertEqual(missing.phase, .incomplete(.status))
        XCTAssertNil(missing.result)
        window.begin(for: .http)
        XCTAssertEqual(window.entry, .socks, "A second start cannot redirect the final reading")
        window.read(reply, at: start + .seconds(46))
        window.end(.guideClosed)
        XCTAssertEqual(window.phase, .complete(46))
        XCTAssertNotNil(window.endedAt)
        XCTAssertNil(window.activeID)
        XCTAssertEqual(window.result?.tcp, .replied)
        XCTAssertEqual(window.result?.udp, .sent)

        for reason in [TrafficCheckWindow.Interruption.user, .sleep, .guideClosed] {
            window.begin(for: .http)
            XCTAssertNil(window.result)
            XCTAssertNil(window.endedAt)
            window.read(initial, at: start)
            window.read(reply, at: start + .seconds(1))
            XCTAssertEqual(window.result?.tcp, .waiting)
            XCTAssertNil(window.result?.udp)
            XCTAssertEqual(window.result?.otherTraffic, true)
            window.end(reason)
            window.read(reply, at: start + .seconds(2))
            XCTAssertEqual(window.phase, .incomplete(reason))
            XCTAssertNil(window.result)
        }
        window.begin(for: .socks)
        window.read(initial, at: start)
        window.read(reply, at: start + .seconds(50))
        XCTAssertEqual(window.phase, .incomplete(.status))
        XCTAssertNil(window.result)
    }

    func testBoundedCommandTimeoutAndCancellation() async throws {
        let helper = CoreProgram(executable: URL(fileURLWithPath: "/bin/sleep"), version: "test")
        let folder = FileManager.default.temporaryDirectory
        do {
            _ = try await helper.command(["8"], directory: folder, limit: .milliseconds(200))
            XCTFail("The blocked child completed")
        } catch {
            XCTAssertEqual(error as? LocalIssue, .timeout)
        }
        let run = Task { try await helper.command(["8"], directory: folder) }
        try await Task.sleep(for: .milliseconds(200))
        run.cancel()
        do {
            _ = try await run.value
            XCTFail("Cancellation was ignored")
        } catch {
            XCTAssertTrue(error is CancellationError)
        }
    }
}

extension ClientTests {
    func testPrivatePinReviewAndRemovalWarning() async throws {
        let f = try LocalFixture()
        let input = try String(contentsOf: f.yaml, encoding: .utf8)
        let pin = "sha256/" + String(repeating: "A", count: 43)  // Synthetic public pin.
        let pinned = input.replacingOccurrences(of: "cert_pin: null", with: "cert_pin: \(pin)")
        XCTAssertTrue(input != pinned)
        try pinned.write(to: f.yaml, atomically: false, encoding: .utf8)
        let ordinary = try await f.core.preview(f.yaml)
        XCTAssertTrue(ordinary.trust.outerPin)
        XCTAssertNil(ordinary.identity.serverPin)
        let old = try await f.library.prepare(.yaml(f.yaml))
        let library = try f.library.save(old, name: "One", in: Catalog())
        let profile = try XCTUnwrap(library.selected)
        try input.write(to: f.yaml, atomically: false, encoding: .utf8)
        let replacement = try await f.library.prepare(.yaml(f.yaml), updating: profile)
        defer { f.library.discard(replacement) }
        let before = try XCTUnwrap(replacement.previous)
        XCTAssertEqual(before.identity.serverPin, pin)
        XCTAssertTrue(replacement.preview.identity.changes?.contains(.outerPin) == true)
        XCTAssertTrue(replacement.preview.protectionWarning(from: before)?.contains("pinned certificate") == true)
        XCTAssertNil(before.protectionWarning(from: before))
        XCTAssertNil(replacement.preview.identity.serverPin)
    }
}

extension ClientTests {
    func testRemovingAnExternalPortOverrideRestoresTheReviewedProfile() async throws {
        let fixture = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Original"))
        let profile = try XCTUnwrap(model.catalog.selected)
        var external = model.catalog
        let ports = Ports(socks: try freePort(), http: 0, dns: nil)
        try external.change(profile.id) { $0.localPorts = ports }
        try fixture.library.persist(external, replacing: model.catalog)
        model.discover()
        XCTAssertEqual(model.catalog.selected?.localPorts, ports)
        model.resetPorts()
        XCTAssertNil(model.catalog.selected?.localPorts)
        model.start()
        try await until { !model.busy && model.phase != .starting }
        XCTAssertEqual(model.phase, .running)
        XCTAssertNil(model.issue)
        await model.shutdown()
    }

    func testOpeningPortsAfterRelaunchBindsTheVisibleOfflineReview() async throws {
        let fixture = try LocalFixture()
        let replacement = try LocalFixture()
        let library = fixture.library
        let candidate = try await library.prepare(.yaml(fixture.yaml))
        let installed = try library.save(candidate, name: "Saved", in: Catalog())
        let profile = try XCTUnwrap(installed.selected)
        let model = ClientModel(library: library)
        XCTAssertNil(model.preview)
        model.beginImport(updating: profile, ports: true)
        try await until { !model.busy }
        await model.cancelImport()
        model.endImport()
        XCTAssertNotNil(model.preview)
        XCTAssertTrue(model.canStart)
        try Data(contentsOf: replacement.yaml).write(to: library.client(for: profile))
        model.start()
        try await until { !model.busy && model.phase != .starting }
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertEqual(model.issue, .reviewChanged)
        XCTAssertTrue(model.needsStartReview)
        await model.shutdown()
    }

    func testReloadingSameSelectionPreservesReviewOfRestoredFiles() async throws {
        let fixture = try LocalFixture()
        let replacement = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reviewed"))
        let profile = try XCTUnwrap(model.catalog.selected)
        let file = fixture.library.client(for: profile)
        let restored = try Data(contentsOf: replacement.yaml)
        try restored.write(to: file)
        let other = ClientModel(library: fixture.library)
        other.rename(profile, to: "Changed elsewhere")
        XCTAssertNil(other.issue)
        model.discover()
        XCTAssertEqual(model.catalog.selected?.name, "Changed elsewhere")
        XCTAssertTrue(model.canStart)
        model.start()
        try await until { !model.busy && model.phase != .starting }
        XCTAssertEqual(model.issue, .reviewChanged)
        XCTAssertEqual(model.phase, .stopped)
        if model.phase != .stopped { await model.shutdown(); return }
        other.rename(profile, to: "Updated again")
        XCTAssertNil(other.issue)
        model.discover()
        XCTAssertEqual(model.catalog.selected?.name, "Updated again")
        XCTAssertFalse(model.canStart)
        XCTAssertTrue(model.needsStartReview)
        model.reviewCurrent()
        try await until { !model.busy }
        XCTAssertTrue(model.canStart)
        XCTAssertTrue(try Data(contentsOf: file) == restored)
    }

    func testReviewSurvivesTemporaryIndexLoss() async throws {
        for (wholeFolder, changed) in [(false, false), (false, true), (true, false), (true, true)] {
            let fixture = try LocalFixture()
            let other = try LocalFixture()
            let model = ClientModel(library: fixture.library)
            model.prepare(.yaml(fixture.yaml))
            try await until { !model.busy }
            XCTAssertTrue(model.save(name: "Reviewed"))
            let selected = try XCTUnwrap(model.catalog.selected)
            let file = fixture.library.client(for: selected)
            let target = wholeFolder ? fixture.library.root : fixture.library.root.appending(path: "profiles.json")
            let held = fixture.folder.appending(path: "held")
            try FileManager.default.moveItem(at: target, to: held)
            model.discover()
            XCTAssertEqual(model.libraryReady, wholeFolder)
            XCTAssertNil(model.catalog.selected)
            XCTAssertFalse(model.canStart)
            try FileManager.default.moveItem(at: held, to: target)
            if changed { try Data(contentsOf: other.yaml).write(to: file) }
            let restored = try Data(contentsOf: file)
            model.discover()
            XCTAssertEqual(model.catalog.selectedID, selected.id)
            XCTAssertFalse(model.canPrefer)
            model.start()
            try await until { !model.busy && model.phase != .starting }
            XCTAssertEqual(model.phase, changed ? .stopped : .running)
            XCTAssertEqual(model.needsStartReview, changed)
            if changed {
                XCTAssertEqual(model.issue, .reviewChanged)
                XCTAssertTrue(model.listeners == nil)
            }
            XCTAssertTrue(try Data(contentsOf: file) == restored)
            await model.shutdown()
        }
    }

    func testRestoringIndexCannotDismissAnEarlierReviewWarning() async throws {
        let fixture = try LocalFixture()
        let other = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reviewed"))
        let selected = try XCTUnwrap(model.catalog.selected)
        let file = fixture.library.client(for: selected)
        let original = try Data(contentsOf: file)
        try Data(contentsOf: other.yaml).write(to: file)
        model.start()
        try await until { !model.busy && model.phase != .starting }
        XCTAssertTrue(model.needsStartReview)
        let index = fixture.library.root.appending(path: "profiles.json")
        let contents = try Data(contentsOf: index)
        try Data("interrupted".utf8).write(to: index)
        model.discover()
        model.discover()
        XCTAssertFalse(model.libraryReady)
        try original.write(to: file)
        try contents.write(to: index)
        model.repair(fromBackup: true)
        XCTAssertEqual(model.catalog.selectedID, selected.id)
        XCTAssertTrue(model.needsStartReview)
        XCTAssertFalse(model.canStart)
        XCTAssertFalse(model.canPrefer)
        model.beginImport(updating: selected, ports: true)
        XCTAssertFalse(model.importing)
        model.reviewCurrent()
        try await until { !model.busy }
        XCTAssertTrue(model.canStart)
        XCTAssertTrue(try Data(contentsOf: index) == contents)
    }

    func testRestoredIndexRespectsAnExplicitSwitchOrClearedSelection() async throws {
        for clear in [false, true] {
            let fixture = try LocalFixture()
            let other = try LocalFixture()
            let library = fixture.library
            let first = try await library.prepare(.yaml(fixture.yaml))
            let catalog = try library.save(first, name: "First", in: Catalog())
            let alternate = try XCTUnwrap(catalog.selected)
            let second = try await library.prepare(.yaml(other.yaml))
            let saved = try library.save(second, name: "Second", in: catalog)
            let selected = try XCTUnwrap(saved.selected)
            let model = ClientModel(library: library)
            model.reviewCurrent()
            try await until { !model.busy }
            try Data(contentsOf: fixture.yaml).write(to: library.client(for: selected))
            model.start()
            try await until { !model.busy && model.phase != .starting }
            XCTAssertTrue(model.needsStartReview)

            let index = library.root.appending(path: "profiles.json")
            let held = fixture.folder.appending(path: "held")
            try FileManager.default.moveItem(at: index, to: held)
            model.discover()
            try FileManager.default.moveItem(at: held, to: index)
            let editor = ClientModel(library: library)
            if clear { editor.select(nil) } else { editor.select(alternate, confirmed: true) }
            try await until { !editor.busy }
            XCTAssertNil(editor.issue)
            model.discover()
            XCTAssertEqual(model.catalog.selectedID, clear ? nil : alternate.id)
            XCTAssertFalse(model.needsStartReview)
            XCTAssertEqual(model.canStart, !clear)
            XCTAssertFalse(model.canPrefer)
            XCTAssertTrue(try library.load() == editor.catalog)
        }
    }

    func testPortEditDoesNotAcceptAReplacedProfile() async throws {
        let fixture = try LocalFixture()
        let other = try LocalFixture()
        let model = ClientModel(library: fixture.library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reviewed"))
        let selected = try XCTUnwrap(model.catalog.selected)
        let file = fixture.library.client(for: selected)
        let replacement = try Data(contentsOf: other.yaml)
        let input = ImportSource.ports(selected, Ports(socks: try freePort(), http: 0, dns: nil))
        model.beginImport(updating: selected, ports: true)
        try replacement.write(to: file)
        model.prepare(input)
        try await until { !model.busy }
        XCTAssertTrue(model.candidate == nil)
        XCTAssertEqual(model.issue, .reviewChanged)
        XCTAssertTrue(model.needsStartReview)
        await model.cancelImport()
        model.endImport()
        XCTAssertFalse(model.canStart)
        XCTAssertTrue(try fixture.library.load().selected == selected)
        XCTAssertTrue(try Data(contentsOf: file) == replacement)
        model.reviewCurrent()
        try await until { !model.busy }
        model.beginImport(updating: selected, ports: true)
        model.prepare(input)
        try await until { !model.busy }
        let candidate = try XCTUnwrap(model.candidate)
        XCTAssertTrue(model.savePorts(confirmedID: candidate.id))
        model.endImport()
        XCTAssertTrue(model.canStart)
        XCTAssertTrue(try Data(contentsOf: file) == replacement)

        // Restoring the original ports is a deliberate change. The same
        // reviewed profile can still be edited without another recheck.
        model.resetPorts()
        model.beginImport(updating: selected, ports: true)
        try await until { !model.busy }
        model.prepare(input)
        try await until { !model.busy }
        XCTAssertNotNil(model.candidate?.localPorts)
        await model.cancelImport()
        model.endImport()
        XCTAssertNil(model.catalog.selected?.localPorts)
        XCTAssertTrue(model.canStart)
    }

    func testResettingPortsDoesNotAuthorizeDifferentCredentials() async throws {
        for detectedBeforeReset in [false, true] {
            let fixture = try LocalFixture()
            let replacement = try LocalFixture()
            let model = ClientModel(library: fixture.library)
            model.prepare(.yaml(fixture.yaml))
            try await until { !model.busy }
            XCTAssertTrue(model.save(name: "Reviewed"))
            let profile = try XCTUnwrap(model.catalog.selected)
            model.beginImport(updating: profile, ports: true)
            model.prepare(.ports(profile, Ports(socks: try freePort(), http: 0, dns: nil)))
            try await until { !model.busy }
            XCTAssertTrue(model.savePorts(confirmedID: model.candidate?.id))
            model.endImport()
            let file = fixture.library.client(for: profile)
            let restored = try Data(contentsOf: replacement.yaml)
            try restored.write(to: file)
            if detectedBeforeReset {
                model.start()
                try await until { !model.busy && model.phase != .starting }
                XCTAssertEqual(model.issue, .reviewChanged)
                XCTAssertTrue(model.needsStartReview)
            }
            model.resetPorts()
            XCTAssertNil(model.catalog.selected?.localPorts)
            if !detectedBeforeReset {
                model.start()
                try await until { !model.busy && model.phase != .starting }
                XCTAssertEqual(model.issue, .reviewChanged)
            }
            XCTAssertEqual(model.phase, .stopped)
            XCTAssertFalse(model.canStart)
            XCTAssertTrue(model.needsStartReview)
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertTrue(model.canStart)
            XCTAssertTrue(try Data(contentsOf: file) == restored)
            await model.shutdown()
        }
    }

    func testOneTimeScheduleWarnsOnlyAfterAnAutomaticSwitchSinceReview() {
        func switched(_ seconds: Double, automatic: Bool = true, next: Int64? = 100, usingNext: Bool = false) -> Bool {
            let schedule = CheckResult.CredentialSchedule(
                checkedAt: usingNext ? 100 : 90, nextAt: next, automatic: automatic,
                nextReferenced: next != nil, usingNext: usingNext)
            return schedule.switchedSinceReview(at: Date(timeIntervalSince1970: seconds))
        }
        XCTAssertFalse(switched(99.999))
        XCTAssertTrue(switched(100))
        XCTAssertTrue(switched(101))
        XCTAssertFalse(switched(101, automatic: false))
        XCTAssertFalse(switched(101, next: nil))
        XCTAssertFalse(switched(101, usingNext: true))
    }

    func testPortReviewAfterLibraryConflictOffersOnlyUseOnce() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let checked = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(checked, name: "Original", in: Catalog())
        let profile = try XCTUnwrap(saved.selected)
        let original = try Data(contentsOf: library.client(for: profile))
        let model = ClientModel(library: library)
        model.beginImport(updating: profile, ports: true)
        try await until { !model.busy }
        let input = ImportSource.ports(profile, Ports(socks: try freePort(), http: 0, dns: nil))
        model.prepare(input)
        try await until { !model.busy }
        let first = try XCTUnwrap(model.candidate?.id)
        XCTAssertEqual(ImportView(client: model).initialChoice, .ports)

        let editor = ClientModel(library: library)
        editor.rename(profile, to: "Changed elsewhere")
        XCTAssertNil(editor.issue)
        let index = library.root.appending(path: "profiles.json")
        let edited = try Data(contentsOf: index)
        XCTAssertFalse(model.savePorts(confirmedID: first))
        XCTAssertEqual(model.issue, .libraryChanged)
        XCTAssertEqual(ImportView(client: model).initialChoice, .once)
        model.discard()
        model.issue = nil
        model.prepare(input)
        try await until { !model.busy }
        let second = try XCTUnwrap(model.candidate?.id)
        XCTAssertNotEqual(first, second)
        XCTAssertTrue(model.canImport)
        XCTAssertFalse(model.canManage)
        XCTAssertEqual(ImportView(client: model).initialChoice, .once)
        XCTAssertFalse(model.savePorts(confirmedID: second))
        XCTAssertFalse(model.useOnce(confirmedID: first))
        XCTAssertEqual(model.issue, .confirmation)
        await model.cancelImport()
        model.endImport()
        model.discover()
        XCTAssertTrue(model.canManage)
        XCTAssertTrue(model.catalog == editor.catalog)
        XCTAssertTrue(try Data(contentsOf: index) == edited)
        XCTAssertTrue(try Data(contentsOf: library.client(for: profile)) == original)
    }

    func testLocalPortsReuseOneInstalledCredential() async throws {
        let f = try LocalFixture()
        let original = try await f.library.prepare(.yaml(f.yaml))
        let installed = try f.library.save(original, name: "Saved", in: Catalog())
        let profile = try XCTUnwrap(installed.selected)
        let file = f.library.client(for: profile)
        let bytes = try Data(contentsOf: file)
        let index = f.library.root.appending(path: "profiles.json")
        let backup = f.library.root.appending(path: "profiles.backup.json")
        let contents = try FileManager.default.contentsOfDirectory(atPath: f.library.root.path).sorted()
        let model = ClientModel(library: f.library)
        XCTAssertNil(model.preview)
        model.beginImport(updating: profile, ports: true)
        try await until { !model.busy }
        XCTAssertNotNil(model.preview)
        let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard socket >= 0 else { throw LocalIssue.localIO }
        defer { Darwin.close(socket) }
        let port = try reserveLocalPort(socket)
        XCTAssertEqual(Darwin.listen(socket, 1), 0)
        let preferences = Ports(socks: port, http: 0, dns: nil)
        model.prepare(.ports(profile, preferences))
        try await until { !model.busy }
        let checkedID = try XCTUnwrap(model.candidate?.id)
        XCTAssertFalse(model.savePorts(confirmedID: nil))
        let intact = try Data(contentsOf: index)
        try Data().write(to: index)
        XCTAssertFalse(model.savePorts(confirmedID: checkedID))
        XCTAssertNil(model.catalog.selected?.localPorts)
        XCTAssertNotNil(model.candidate)
        try intact.write(to: index)
        XCTAssertTrue(model.savePorts(confirmedID: checkedID))
        model.endImport()
        let reopened = ClientModel(library: f.library)
        XCTAssertEqual(reopened.catalog.profiles.count, 1)
        XCTAssertEqual(reopened.catalog.selected?.localPorts, preferences)
        XCTAssertNil(reopened.preview)
        reopened.start()
        try await until { reopened.phase == .running || reopened.issue != nil }
        XCTAssertEqual(reopened.issue, .addressInUse)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: f.library.root.path).sorted(), contents)
        reopened.retryWithFreePorts()
        try await until { reopened.phase == .running || reopened.issue != nil }
        XCTAssertNotNil(reopened.preview, "File review did not finish before the temporary start")
        XCTAssertNil(reopened.issue)
        let live = try XCTUnwrap(reopened.listeners)
        XCTAssertNotEqual(Ports(live).socks, port)
        XCTAssertTrue(reopened.temporary)
        XCTAssertFalse(reopened.usingOnce)
        await stop(reopened)
        XCTAssertEqual(reopened.catalog.selected?.lastListeners, live)
        XCTAssertEqual(try f.library.load().selected?.localPorts, preferences)
        reopened.resetPorts()
        XCTAssertNil(try f.library.load().selected?.localPorts)
        reopened.start()
        try await until { reopened.phase == .running || reopened.issue != nil }
        XCTAssertNil(reopened.issue)
        XCTAssertFalse(reopened.temporary)
        await stop(reopened)
        for url in [index, backup] {
            let metadata = try String(contentsOf: url, encoding: .utf8)
            XCTAssertFalse(metadata.contains("secret") || metadata.contains("credential_id"))
        }
        XCTAssertTrue(try Data(contentsOf: file) == bytes)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: f.library.root.path).sorted(), contents)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: file.deletingLastPathComponent().path), ["client.yaml"])
    }

    func testBrowsingDoesNotPreviewSavedFiles() async throws {
        let f = try LocalFixture()
        var catalog = Catalog()
        for name in ["First", "Second"] {
            let review = try await f.library.prepare(.yaml(f.yaml))
            catalog = try f.library.save(review, name: name, in: catalog)
        }
        let first = try XCTUnwrap(catalog.profiles.first)
        // Neither browsing nor trying an independent file needs the missing body.
        let url = f.library.client(for: first)
        try FileManager.default.moveItem(at: url, to: f.folder.appending(path: "parked"))
        #if DEBUG
            let lookups = OSAllocatedUnfairLock(initialState: [UUID]())
            var observed = f.library
            observed.observeClientLookup = { id in lookups.withLock { $0.append(id) } }
        #else
            let observed = f.library
        #endif
        let browsing = ClientModel(library: observed)
        browsing.select(first)
        try await until { !browsing.busy }
        XCTAssertNil(browsing.issue)
        XCTAssertEqual(browsing.catalog.selectedID, first.id)
        XCTAssertNil(browsing.preview)
        browsing.beginImport()
        browsing.prepare(.yaml(f.yaml))
        try await until { !browsing.busy }
        XCTAssertTrue(browsing.useOnce())
        browsing.endImport()
        try await until { browsing.phase == .running || browsing.issue != nil }
        XCTAssertNil(browsing.issue)
        await stop(browsing)
        #if DEBUG
            XCTAssertTrue(lookups.withLock { $0.isEmpty })
        #endif
        browsing.reviewCurrent()
        try await until { !browsing.busy }
        XCTAssertNotNil(browsing.issue)
        XCTAssertNil(browsing.preview)
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
        #if DEBUG
            // Explicit review must reach the instrumented lookup, even on failure.
            XCTAssertEqual(lookups.withLock { $0 }, [first.id])
            lookups.withLock { $0.removeAll() }
        #endif
        let other = try XCTUnwrap(catalog.profiles.first { $0.id != first.id })
        let replacement = try await observed.prepare(.yaml(f.yaml), updating: other)
        defer { observed.discard(replacement) }
        XCTAssertNotNil(replacement.previous)
        #if DEBUG
            XCTAssertEqual(Set(lookups.withLock { $0 }), [other.id])
        #endif
    }

    func testReviewAndUseOnceDoNotPersistOrChangeSelection() async throws {
        let f = try LocalFixture()
        let model = ClientModel(library: f.library)
        let original = try Data(contentsOf: f.yaml)
        for source in [ImportSource.yaml(f.yaml), try f.portable()] {
            model.beginImport()
            model.prepare(source)
            try await until { !model.busy }
            let candidate = try XCTUnwrap(model.candidate)
            XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: candidate.checked.path).isEmpty)
            XCTAssertTrue(try f.library.load().profiles.isEmpty)
            XCTAssertTrue(model.useOnce(freePorts: true))
            model.endImport()
            XCTAssertTrue(model.usingOnce)
            XCTAssertNil(model.candidate)
            try await until { model.phase == .running || model.issue != nil }
            XCTAssertNil(model.issue)
            XCTAssertTrue(model.hasReport)
            XCTAssertEqual(model.menuProfileName, "One-Time Session")
            XCTAssertNil(model.revisionStatus)
            let reading = try model.prepareExport()
            XCTAssertTrue(reading.description.contains("one-time session"))
            let export = f.folder.appending(path: UUID().uuidString + ".json")
            XCTAssertFalse(FileManager.default.fileExists(atPath: export.path))
            try model.export(to: export, snapshot: reading)
            let text = try String(contentsOf: export, encoding: .utf8)
            for marker in ["127.0.0.1", "localhost", "mv1_", "credential", f.folder.path] {
                XCTAssertFalse(text.contains(marker))
            }
            model.guide = true
            model.trafficCheck.begin(for: model.guideEntry)
            model.trafficCheck.read(model.latest?.report)
            XCTAssertNotNil(model.trafficCheck.result)
            XCTAssertTrue(try f.library.discover(in: model.catalog).isEmpty)
            XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: candidate.checked.path).isEmpty)
            model.refresh()
            await stop(model)
            XCTAssertNil(model.issue)
            XCTAssertNil(model.preview)
            XCTAssertNil(model.report)
            XCTAssertFalse(model.hasReport)
            XCTAssertNil(model.latest)
            XCTAssertNil(model.trafficCheck.entry)
            XCTAssertNil(model.trafficCheck.result)
            XCTAssertNil(model.trafficCheck.endedAt)
            XCTAssertThrowsError(try model.prepareExport())
            XCTAssertTrue(try String(contentsOf: export, encoding: .utf8) == text)
            XCTAssertNil(model.catalog.selectedID)
            XCTAssertFalse(model.usingOnce)
            XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: f.library.root.path).isEmpty)
        }
        model.beginImport()
        model.prepare(.yaml(f.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Saved"))
        model.endImport()
        let catalog = model.catalog
        let saved = try XCTUnwrap(catalog.selected)
        let index = f.library.root.appending(path: "profiles.json")
        let bytes = try Data(contentsOf: index)
        model.beginImport(updating: saved, ports: true)
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertNotNil(model.preview)
        model.prepare(.ports(saved, Ports(socks: 0, http: 0, dns: nil)))
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .unchangedPorts)
        XCTAssertNil(model.candidate)
        model.prepare(.ports(saved, Ports(socks: try freePort(), http: 0, dns: nil)))
        try await until { !model.busy }
        XCTAssertFalse(model.useOnce())
        XCTAssertEqual(model.issue, .confirmation)
        XCTAssertTrue(model.useOnce(confirmedID: model.candidate?.id, freePorts: true))
        model.endImport()
        try await until { model.phase == .running || model.issue != nil }
        XCTAssertNil(model.issue)
        XCTAssertEqual(model.menuProfileName, "One-Time Session")
        XCTAssertEqual(model.revisionStatus, "Next start · Revision 1 · Saved")
        XCTAssertEqual(model.catalog, catalog)
        await stop(model)
        XCTAssertEqual(model.revisionStatus, "Next start · Revision 1")
        XCTAssertEqual(model.catalog, catalog)
        XCTAssertEqual(try f.library.load(), catalog)
        XCTAssertTrue(try Data(contentsOf: index) == bytes)
        XCTAssertTrue(try Data(contentsOf: f.yaml) == original)
        XCTAssertTrue(try Data(contentsOf: f.library.client(for: saved)) == original)
    }

    func testCancelOrQuitDuringLargePrivateReview() async throws {
        let f = try LocalFixture()
        let model = ClientModel(library: f.library)
        // Larger than one pipe buffer. Never log the document or put it in an argument.
        let tail = "\n#" + String(repeating: "x", count: 128 * 1024) + "\n"
        let text = try String(contentsOf: f.yaml, encoding: .utf8) + tail
        try text.write(to: f.yaml, atomically: false, encoding: .utf8)
        for attempt in 0...2 {
            model.beginImport()
            model.prepare(.yaml(f.yaml))
            try await until { !model.busy }
            XCTAssertNotNil(model.candidate)
            if attempt != 0 { XCTAssertTrue(model.useOnce()) }
            model.endImport()
            if attempt == 1 { await stop(model) }
            if attempt == 2 { await model.shutdown() }
            XCTAssertNil(model.issue)
            XCTAssertEqual(model.phase, .stopped)
            XCTAssertTrue(try FileManager.default.contentsOfDirectory(atPath: f.library.root.path).isEmpty)
        }
    }

    func testFileReviewReadsACompleteFrameAfterTheHelperExits() throws {
        let frame = Data([77, 86, 83, 1, 0, 0, 0, 1, 1])
        for reply in [frame, Data(frame.dropLast()), frame + Data([1])] {
            let channel = try ReviewChannel()
            try channel.child.write(contentsOf: reply)
            XCTAssertEqual(shutdown(channel.child.fileDescriptor, SHUT_WR), 0)
            // exchange closes the last copy of the finished helper's end.
            if reply == frame {
                XCTAssertNotNil(try channel.exchange(nil))
            } else {
                XCTAssertThrowsError(try channel.exchange(nil))
            }
        }
    }

    func testFrameAndAddressChangesAreUnambiguous() throws {
        for bad in [
            Data(), Data([77, 86, 83, 1, 0, 0, 0, 1]),
            Data([77, 86, 83, 2, 0, 0, 0, 1, 1]), Data([77, 86, 83, 1, 0, 0, 0, 1, 1, 1]),
        ] {
            XCTAssertThrowsError(try SessionDocument(frame: bad))
        }
        let before = Listeners(socks: "127.0.0.1:0", http: nil, dns: nil)
        let moved = Listeners(socks: "[::1]:0", http: nil, dns: nil)
        let label = try XCTUnwrap(moved.changes(from: before).first)
        XCTAssertTrue(label.contains("127.0.0.1") && label.contains("[::1]") && label.contains("automatic"))
        let fixed = Ports(socks: 1234, http: nil, dns: nil)
        var profile = Profile(id: UUID(), name: "Previous", source: .yaml, imported: .now, lastPorts: fixed)
        let actual = Listeners(socks: "[::1]:1234", http: nil, dns: nil)
        XCTAssertTrue(actual.changes(since: profile, configured: fixed).contains { $0.contains("unknown") })
        profile.lastListeners = Listeners(socks: "127.0.0.1:1234", http: nil, dns: nil)
        profile.lastConfiguredPorts = Ports(socks: 0, http: nil, dns: nil)
        let changes = actual.changes(since: profile, configured: fixed)
        XCTAssertEqual(changes, ["SOCKS5  127.0.0.1:1234 → [::1]:1234", "SOCKS5 · Now fixed"])
    }
}

extension ClientTests {
    private func withAnsweredProfile(
        recover: Bool = false, _ check: (ClientModel, ProfileLibrary) async throws -> Void
    ) async throws {
        let fixture = try LocalFixture()
        let peer = try startPreferencePeer(in: fixture.folder)
        defer {
            peer.stopUnresponsiveHelper()
            peer.waitUntilExit()
            withExtendedLifetime(fixture) {}
        }
        let library = fixture.library
        let folder = fixture.folder
        try await until { FileManager.default.fileExists(atPath: folder.appending(path: "ready").path) }
        let initial = try await library.prepare(.yaml(fixture.yaml))
        let catalog = try library.save(initial, name: "Previous", in: Catalog())
        let parent = try XCTUnwrap(catalog.selected)
        let draft = try await library.prepare(.yaml(folder.appending(path: "original.yaml")), updating: parent)
        let model: ClientModel
        if recover {
            // A save stopped after writing the private file, before moving it into the index.
            let file = draft.checked.appending(path: "client.yaml")
            try draft.document.save(to: file)
            let bytes = try Data(contentsOf: file)
            model = ClientModel(library: library)
            XCTAssertEqual(model.recovery.count, 1)
            let copy = try XCTUnwrap(model.recovery.first)
            XCTAssertTrue(copy.unfinished)
            model.inspect(copy)
            try await until { !model.busy }
            XCTAssertNotNil(model.recoveryPreview)
            try Data(contentsOf: fixture.yaml).write(to: file)
            model.register(name: "Recovered")
            try await until { !model.busy }
            XCTAssertEqual(model.issue, .recoveryChanged)
            XCTAssertTrue(try library.load() == catalog)
            XCTAssertNil(model.recoveryPreview)
            try bytes.write(to: file)
            model.inspect(copy)
            try await until { !model.busy }
            model.register(name: "Recovered")
            try await until { !model.busy }
            XCTAssertEqual(model.catalog.selectedID, parent.id)
            XCTAssertTrue(model.recovery.isEmpty)
            let recovered = try XCTUnwrap(model.catalog.profiles.first { $0.id == copy.id })
            XCTAssertTrue(recovered.recovered == true)
            XCTAssertNil(recovered.lastLocalReply)
            model.select(recovered)
            XCTAssertEqual(model.issue, .confirmation)
            model.select(recovered, confirmed: true)
            try await until { !model.busy }
            XCTAssertTrue(try Data(contentsOf: library.client(for: recovered)) == bytes)
            XCTAssertNil(model.report)
            XCTAssertFalse(model.canPrefer)
        } else {
            _ = try library.save(draft, name: "Trial", in: catalog)
            model = ClientModel(library: library)
        }
        XCTAssertEqual(model.catalog.selectedID, draft.id)
        model.start()
        do {
            try await until { model.availableListeners != nil || model.issue != nil }
            let port = Ports(try XCTUnwrap(model.availableListeners)).socks
            try Data(String(port).utf8).write(to: folder.appending(path: "original.port"), options: .atomic)
            try await until { FileManager.default.fileExists(atPath: folder.appending(path: "original.passed").path) }
            try await until { model.canPrefer && model.report?.activity.udpFirstDelivery != nil }
            XCTAssertEqual(model.catalog.selectedID, draft.id)
            try await check(model, library)
        } catch {
            await model.shutdown()
            throw error
        }
        await model.shutdown()
    }

    func testRecoveredCopyNeedsNewReviewAndGetsItsOwnReply() async throws {
        try await withAnsweredProfile(recover: true) { model, library in
            await stop(model)
            let saved = try library.load()
            XCTAssertTrue(saved.selected?.recovered == true)
            XCTAssertNotEqual(saved.selected?.preferred, true)
            XCTAssertNotNil(saved.selected?.lastTCPReply)
            XCTAssertNotNil(saved.selected?.lastUDPDelivery)
            XCTAssertEqual(saved.lastSuccessful?.id, saved.selectedID)
        }
    }

    func testPreferenceReadsPastAFailureBeforeConfirmation() async throws {
        try await checkPreferenceFailure(afterClick: false)
    }

    func testPreferenceReadsAFailureDuringConfirmation() async throws {
        try await checkPreferenceFailure(afterClick: true)
    }

    private func checkPreferenceFailure(afterClick: Bool) async throws {
        try await withAnsweredProfile { model, library in
            // Close a second connection immediately before or after clicking. Wait for
            // the core's EOF without letting the model receive the next status yet.
            XCTAssertTrue(model.canPrefer)
            if afterClick { model.keepUpdate() }
            let fd = try connectToSOCKS(model)
            defer { Darwin.close(fd) }
            guard shutdown(fd, SHUT_WR) == 0 else { throw LocalIssue.localIO }
            var response = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
            var byte: UInt8 = 0
            guard poll(&response, 1, 2000) == 1, Darwin.read(fd, &byte, 1) == 0 else {
                throw LocalIssue.timeout
            }
            XCTAssertEqual(model.report?.local.socksInvalid, 0)
            XCTAssertEqual(model.busy, afterClick)
            if !afterClick {
                XCTAssertTrue(model.canPrefer)
                model.keepUpdate()
            }
            try await until { !model.busy && model.report?.local.socksInvalid == 1 }
            XCTAssertFalse(model.canPrefer)
            XCTAssertTrue(model.catalog.selected?.isTrial == true)
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
            await stop(model)
            XCTAssertFalse(model.canPrefer)
        }
    }

    func testUnavailableStatusDuringConfirmationDoesNotPersistTheOldReply() async throws {
        try await withAnsweredProfile { model, library in
            model.keepUpdate()
            XCTAssertTrue(model.busy)
            model.updateMenu(at: try XCTUnwrap(model.latest?.time).addingTimeInterval(7))
            XCTAssertTrue(model.statusOverdue)
            try await until { !model.busy }
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
            model.updateMenu(at: .now)
            XCTAssertTrue(model.canPrefer)
        }
    }

    func testStoppingDuringConfirmationKeepsTheCleanFinalTrialSeparate() async throws {
        try await withAnsweredProfile { model, library in
            model.keepUpdate()
            XCTAssertTrue(model.busy)
            model.stop()
            try await until { model.phase == .stopped && !model.busy }
            XCTAssertTrue(model.finalSample)
            XCTAssertTrue(model.canPrefer)
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
            model.keepUpdate()
            try await until { !model.busy }
            XCTAssertEqual(try library.load().selected?.preferred, true)
        }
    }

    func testCredentialSwitchDuringConfirmationInvalidatesTheOldReply() async throws {
        try await withAnsweredProfile { model, library in
            model.keepUpdate()
            XCTAssertTrue(model.busy)
            // The fixture switches in 2100. Exercise the model boundary without changing the clock.
            model.checkCredentialSchedule(at: .distantFuture)
            try await until { !model.busy }
            XCTAssertTrue(model.credentialChanged)
            XCTAssertNotNil(model.profileReviewGuidance)
            XCTAssertFalse(model.canPrefer)
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
        }
    }

    func testConfirmationRechecksMaterialAfterRequestingStatus() async throws {
        try await withAnsweredProfile { model, library in
            let saved = try XCTUnwrap(model.catalog.selected)
            let file = library.client(for: saved)
            let other = try LocalFixture()
            let updated = try Data(contentsOf: other.yaml)
            model.keepUpdate()
            XCTAssertTrue(model.busy)
            try updated.write(to: file)
            try await until { !model.busy }
            XCTAssertTrue(model.needsStartReview)
            XCTAssertFalse(model.canPrefer)
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
            XCTAssertTrue(try Data(contentsOf: file) == updated)
        }
    }

    func testActiveTransferReminderAndOneWayPreference() async throws {
        try await withAnsweredProfile { model, library in
            let offered = model.preferenceCaution
            XCTAssertNil(offered)
            XCTAssertFalse(model.menuLines.contains { $0.contains("recipient") })
            let sink = socket(AF_INET, SOCK_STREAM, 0)
            guard sink >= 0 else { throw LocalIssue.localIO }
            defer { Darwin.close(sink) }
            let port = try reserveLocalPort(sink)
            guard listen(sink, 1) == 0 else { throw LocalIssue.localIO }
            let app = try connectToSOCKS(model)
            defer { Darwin.close(app) }
            // A local SOCKS5 greeting, a loopback connection and one byte of a one-way upload.
            let message: [UInt8] = [5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1, UInt8(port >> 8), UInt8(port & 255), 42]
            try FileHandle(fileDescriptor: app, closeOnDealloc: false).write(contentsOf: Data(message))
            try await until { model.report?.tcp.activeRelays == 1 }
            var ready = pollfd(fd: sink, events: Int16(POLLIN), revents: 0)
            guard poll(&ready, 1, 2000) == 1 else { throw LocalIssue.timeout }
            let target = accept(sink, nil, nil)
            guard target >= 0 else { throw LocalIssue.localIO }
            defer { Darwin.close(target) }
            ready.fd = target
            var byte: UInt8 = 0
            guard poll(&ready, 1, 2000) == 1, Darwin.read(target, &byte, 1) == 1, byte == 42 else {
                throw LocalIssue.localIO
            }
            let live = try XCTUnwrap(model.summary(at: .now))
            XCTAssertTrue(model.menuLines.contains(try XCTUnwrap(live.transferNotice)))
            XCTAssertTrue(live.transferNotice?.contains("recipient") == true)
            XCTAssertNil(model.summary(at: live.read.addingTimeInterval(7))?.transferNotice)
            XCTAssertTrue(model.canStop)
            XCTAssertTrue(model.canPrefer)
            XCTAssertNotNil(model.preferenceCaution)
            // A confirmation opened before the new request did not show its warning.
            model.keepUpdate(confirming: offered)
            try await until { !model.busy }
            XCTAssertNotEqual(try library.load().selected?.preferred, true)
            XCTAssertTrue(model.canPrefer)

            guard shutdown(app, SHUT_WR) == 0, shutdown(target, SHUT_WR) == 0 else {
                throw LocalIssue.localIO
            }
            try await until { model.report?.tcp.activeRelays == 0 }
            XCTAssertFalse(model.menuLines.contains { $0.contains("recipient") })
            XCTAssertTrue(model.preferenceCaution?.contains("Connection ended without a reply") == true)
            let latest = try XCTUnwrap(model.latest?.time)
            model.keepUpdate()
            try await until { !model.busy }
            XCTAssertGreaterThan(try XCTUnwrap(model.latest?.time), latest)
            XCTAssertEqual(try library.load().selected?.preferred, true)
        }
    }

    func testPreferenceRequiresTheMaterialsThatAnswered() async throws {
        try await preferenceTrials(.credentials)
        try await preferenceTrials(.trust)
    }

    func testPreferenceConflictRequiresACatalogReloadAndNewReply() async throws {
        try await preferenceTrials(.catalog)
    }

    func testPreferenceExpiresAtTheCredentialSwitchWhileRunningAndAfterStop() async throws {
        try await preferenceTrials(.runningSwitch)
        try await preferenceTrials(.stoppedSwitch)
    }

    private func startPreferencePeer(in folder: URL) throws -> Process {
        guard let driver = ProcessInfo.processInfo.environment["MAVERICK_REVISION_DRIVER"] else {
            throw XCTSkip("Run the Mac checks with the isolated revision peer")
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
        return peer
    }

    func testClearingAndRestoringAfterExternalChangesRequireReloadAndFreshReply() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let folder = fixture.folder
        let peer = try startPreferencePeer(in: folder)
        defer {
            peer.stopUnresponsiveHelper()
            peer.waitUntilExit()
            withExtendedLifetime(fixture) {}
        }
        let files = FileManager.default
        try await until { !peer.isRunning || files.fileExists(atPath: folder.appending(path: "ready").path) }
        guard peer.isRunning else { throw LocalIssue.unavailable }
        let initial = try await library.prepare(.yaml(fixture.yaml))
        var catalog = try library.save(initial, name: "Previous", in: Catalog())
        let base = try XCTUnwrap(catalog.selected)
        let a = try await library.prepare(.yaml(folder.appending(path: "original.yaml")), updating: base)
        catalog = try library.save(a, name: "First trial", in: catalog)
        let first = try XCTUnwrap(catalog.selected)
        let b = try await library.prepare(.yaml(folder.appending(path: "update.yaml")), updating: first)
        catalog = try library.save(b, name: "Second trial", in: catalog)
        let second = try XCTUnwrap(catalog.selected)
        let model = ClientModel(library: library)
        let other = ClientModel(library: library)
        let index = library.root.appending(path: "profiles.json")
        let backup = library.root.appending(path: "profiles.backup.json")

        for (phase, trial) in [("original", first), ("update", second), ("rollback", first)] {
            model.select(trial, confirmed: true)
            try await until { !model.busy }
            XCTAssertEqual(model.catalog.selectedID, trial.id)
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertNotNil(model.preview)
            XCTAssertFalse(model.canPrefer, "Offline review cannot replace a new reply")
            model.start()
            do {
                try await until { model.phase == .running || model.issue != nil }
                let port = Ports(try XCTUnwrap(model.availableListeners)).socks
                let passed = folder.appending(path: phase + ".passed")
                try Data(String(port).utf8).write(to: folder.appending(path: phase + ".port"), options: .atomic)
                try await until { !peer.isRunning || files.fileExists(atPath: passed.path) }
                XCTAssertTrue(files.fileExists(atPath: passed.path))
            } catch {
                await model.shutdown()
                throw error
            }
            await stop(model)
            XCTAssertTrue(model.finalSample && model.canPrefer)
            let current = try XCTUnwrap(model.catalog.selected)
            XCTAssertTrue(current.isTrial)
            XCTAssertNotNil(current.lastLocalReply)
            if phase == "rollback" {
                model.keepUpdate()
                try await until { !model.busy }
                XCTAssertNil(model.issue)
                let saved = try library.load()
                XCTAssertEqual(saved.selected?.preferred, true)
                XCTAssertEqual(saved.selected?.name, "Renamed trial")
                XCTAssertNotNil(saved.profiles.first { $0.id == second.id }?.lastLocalReply)
                continue
            }

            other.discover()
            XCTAssertTrue(other.catalog == model.catalog)
            if phase == "original" {
                other.rename(current, to: "Renamed trial")
                XCTAssertEqual(other.catalog.selected?.name, "Renamed trial")
            } else {
                other.select(first, confirmed: true)
                try await until { !other.busy }
                XCTAssertEqual(other.catalog.selectedID, first.id)
            }
            XCTAssertNil(other.issue)
            let changed = try Data(contentsOf: index)
            let previous = try Data(contentsOf: backup)
            if phase == "original" {
                model.select(nil)
            } else {
                model.select(base, confirmed: true)
            }
            try await until { !model.busy }
            XCTAssertEqual(model.issue, .libraryChanged)
            XCTAssertTrue(model.libraryNeedsReload)
            XCTAssertFalse(model.canManage)
            XCTAssertFalse(model.canPrefer)
            XCTAssertEqual(model.catalog.selectedID, current.id)
            XCTAssertTrue(model.hasReport)
            model.issue = nil
            model.keepUpdate()
            XCTAssertFalse(model.busy)
            XCTAssertTrue(model.libraryNeedsReload)
            XCTAssertFalse(model.canPrefer)
            model.discover()
            XCTAssertFalse(model.libraryNeedsReload)
            XCTAssertTrue(model.canManage)
            XCTAssertFalse(model.canPrefer)
            XCTAssertTrue(model.catalog == other.catalog)
            XCTAssertEqual(model.catalog.profiles.first { $0.id == current.id }?.lastLocalReply, current.lastLocalReply)
            XCTAssertTrue(try Data(contentsOf: index) == changed)
            XCTAssertTrue(try Data(contentsOf: backup) == previous)
        }
        try await until { !peer.isRunning }
        XCTAssertEqual(peer.terminationStatus, 0)
    }

    private enum PreferenceTrial { case credentials, trust, catalog, runningSwitch, stoppedSwitch }

    private func preferenceTrials(_ scenario: PreferenceTrial) async throws {
        // The peer requires a real TCP reply and UDP delivery from A, B and
        // then A again. Keep a single catalog ID throughout each sequence.
        let credentials = scenario == .credentials
        let scheduled = scenario == .runningSwitch || scenario == .stoppedSwitch
        let fixture = try LocalFixture()
        let folder = fixture.folder
        let library = fixture.library
        let peer = try startPreferencePeer(in: folder)
        defer {
            peer.stopUnresponsiveHelper()
            peer.waitUntilExit()
        }
        let files = FileManager.default
        try await until { !peer.isRunning || files.fileExists(atPath: folder.appending(path: "ready").path) }
        guard peer.isRunning else { throw LocalIssue.unavailable }
        if scenario == .runningSwitch {
            let temporary = ClientModel(library: library)
            temporary.beginImport()
            temporary.prepare(.yaml(folder.appending(path: "original.yaml")))
            try await until { !temporary.busy }
            XCTAssertTrue(temporary.useOnce(freePorts: true))
            temporary.endImport()
            do {
                try await until { temporary.phase == .running || temporary.issue != nil }
                XCTAssertNil(temporary.issue)
                let next = try XCTUnwrap(temporary.preview?.identity.credentialSchedule?.nextAt)
                let boundary = Date(timeIntervalSince1970: Double(next))
                temporary.updateMenu(at: boundary.addingTimeInterval(-1))
                XCTAssertFalse(temporary.onceSwitchDue)
                temporary.updateMenu(at: boundary)
                XCTAssertTrue(temporary.onceSwitchDue)
                XCTAssertTrue(temporary.statusOverdue)
                XCTAssertNil(temporary.availableListeners)
                XCTAssertFalse(temporary.canPrefer)
                // The split view also asks for the minimum at zero width.
                // Leave space for the header, Stop and the section picker.
                let notice = NSHostingController(rootView: OnceSwitchNotice(client: temporary))
                let minimum = notice.sizeThatFits(in: .zero)
                XCTAssertGreaterThan(minimum.height, 0)
                XCTAssertLessThanOrEqual(minimum.height, 120)
                XCTAssertLessThanOrEqual(minimum.width, 305)
                fits(OnceSwitchNotice(client: temporary), "switch notice", width: 305)
                fits(AppGuide(client: temporary), "switch while status is overdue")
                temporary.updateMenu(at: .now)
                XCTAssertTrue(temporary.onceSwitchDue)
            } catch {
                await temporary.shutdown()
                throw error
            }
            await stop(temporary)
            XCTAssertFalse(temporary.onceSwitchDue)
            XCTAssertFalse(temporary.credentialChanged)
            XCTAssertTrue(try library.load().profiles.isEmpty)
        }
        var catalog = Catalog()
        if scenario == .catalog || scheduled {
            // Make Preferred is shown for a trial with an earlier revision.
            let prior = try await library.prepare(.yaml(fixture.yaml))
            catalog = try library.save(prior, name: "Previous", in: catalog)
        }
        let a = try await library.prepare(.yaml(folder.appending(path: "original.yaml")), updating: catalog.selected)
        let saved = try library.save(a, name: "Trial", in: catalog)
        let selected = try XCTUnwrap(saved.selected)
        let file = library.client(for: selected)
        let ca = library.directory(for: selected).appending(path: "server.pem")
        let certificate = try Data(contentsOf: ca)
        let original = try Data(contentsOf: file)
        let b = try await library.prepare(.yaml(folder.appending(path: "update.yaml")))
        defer { library.discard(b) }
        let replacement = b.checked.appending(path: "client.yaml")
        try b.document.save(to: replacement)
        let update = try Data(contentsOf: replacement)
        let model = ClientModel(library: library)

        func recheck() async throws {
            model.reviewCurrent()
            try await until { !model.busy }
            XCTAssertNil(model.issue)
            XCTAssertNotNil(model.preview)
            XCTAssertEqual(model.catalog.selectedID, selected.id)
        }

        for phase in ["original", "update", "rollback"] {
            var body = phase == "update" ? update : original
            if scheduled && phase == "rollback" {
                // Keep the future slot present but disable its automatic selection.
                typealias Object = [String: Any]
                guard var document = try JSONSerialization.jsonObject(with: body) as? Object,
                    var auth = document["auth"] as? Object, var rotation = auth["rotation"] as? Object
                else { throw LocalIssue.session }
                rotation["auto_switch"] = false
                auth["rotation"] = rotation
                document["auth"] = auth
                body = try JSONSerialization.data(withJSONObject: document, options: .sortedKeys)
            }
            try body.write(to: file)
            try certificate.write(to: ca)
            // Each deliberate replacement starts with its own offline review.
            if phase != "original" { try await recheck() }
            model.start()
            do {
                try await until { model.phase == .running || model.issue != nil }
                let listeners = try XCTUnwrap(model.availableListeners)
                let port = Ports(listeners).socks
                let passed = folder.appending(path: phase + ".passed")
                try Data(String(port).utf8).write(to: folder.appending(path: phase + ".port"), options: .atomic)
                try await until { !peer.isRunning || files.fileExists(atPath: passed.path) }
                XCTAssertTrue(files.fileExists(atPath: passed.path))
                if scenario == .catalog && phase != "rollback" {
                    if phase == "update" { await stop(model) }
                    try await checkPreferenceConflict(model, library: library)
                    continue
                }
                if scheduled {
                    let schedule = try XCTUnwrap(model.preview?.identity.credentialSchedule)
                    let boundary = Date(timeIntervalSince1970: Double(try XCTUnwrap(schedule.nextAt)))
                    XCTAssertEqual(schedule.automatic, phase != "rollback")
                    XCTAssertEqual(schedule.usingNext, phase == "update")
                    if phase == "original" {
                        if scenario == .stoppedSwitch { await stop(model) }
                        XCTAssertEqual(model.phase, scenario == .stoppedSwitch ? .stopped : .running)
                        try await checkCredentialSwitch(model, at: boundary, library: library)
                        XCTAssertTrue(try Data(contentsOf: file) == body)
                        XCTAssertTrue(try Data(contentsOf: ca) == certificate)
                        continue
                    }
                    // B authenticates with its scheduled slot. A on rollback has
                    // automatic switching disabled. Both selections stay valid.
                    model.checkCredentialSchedule(at: boundary.addingTimeInterval(1))
                    if scenario == .runningSwitch && phase == "update" {
                        model.refresh()
                        try await until { model.canPrefer }
                        XCTAssertTrue(model.preview?.identity.credentialSchedule?.usingNext == true)
                        try original.write(to: file)
                        model.keepUpdate()
                        try await until { !model.busy }
                        XCTAssertTrue(model.savedMaterialChanged)
                        XCTAssertFalse(model.canPrefer)
                        XCTAssertTrue(model.preview?.identity.credentialSchedule?.usingNext == true)
                        XCTAssertEqual(model.phase, .running)
                        await stop(model)
                        XCTAssertNil(model.preview)
                        XCTAssertTrue(model.hasReport)
                        XCTAssertTrue(model.needsStartReview)
                        XCTAssertFalse(model.canStart)
                        try await recheck()
                        XCTAssertTrue(model.canStart)
                        XCTAssertTrue(model.preview?.identity.credentialSchedule?.usingNext == false)
                        XCTAssertFalse(model.canPrefer)
                        continue
                    }
                }
            } catch {
                await model.shutdown()
                throw error
            }
            await stop(model)
            XCTAssertTrue(model.finalSample && model.canPrefer)
            let history = model.catalog.selected?.lastLocalReply
            XCTAssertNotNil(history)
            if scheduled && phase == "update" {
                try original.write(to: file)
                model.keepUpdate()
                try await until { !model.busy }
                XCTAssertTrue(model.savedMaterialChanged)
                XCTAssertTrue(model.preview?.identity.credentialSchedule?.usingNext == false)
                XCTAssertTrue(model.needsStartReview)
                XCTAssertFalse(model.canStart)
                XCTAssertTrue(model.profileReviewGuidance?.contains("Recheck Profile") == true)
                XCTAssertFalse(model.canPrefer)
                XCTAssertEqual(model.catalog.selected?.lastLocalReply, history)
                continue
            }
            if !credentials && phase == "rollback" {
                // An immediate confirmation of the unmodified final run is valid.
                model.keepUpdate()
                try await until { !model.busy }
                XCTAssertNil(model.issue)
                XCTAssertEqual(try library.load().selected?.preferred, true)
                continue
            }
            try await recheck()
            XCTAssertTrue(model.canPrefer, "An unchanged review must preserve eligibility")
            let index = library.root.appending(path: "profiles.json")
            let recorded = try Data(contentsOf: index)

            switch (credentials, phase) {
            case (true, "original"):
                try update.write(to: file)
            case (true, _):
                // Change only the unused slot. Public identity, schedule,
                // listener addresses and the slot used on the wire all match.
                typealias Object = [String: Any]
                let other = phase == "update" ? original : update
                guard var document = try JSONSerialization.jsonObject(with: body) as? Object,
                    let alternate = try JSONSerialization.jsonObject(with: other) as? Object,
                    let replacement = (alternate["server"] as? Object)?["secret"] as? String,
                    var server = document["server"] as? Object, var auth = document["auth"] as? Object,
                    var rotation = auth["rotation"] as? Object, var next = rotation["next"] as? Object
                else { throw LocalIssue.session }
                if phase == "update" {
                    server["secret"] = replacement
                    document["server"] = server
                } else {
                    next["secret"] = replacement
                    rotation["next"] = next
                    auth["rotation"] = rotation
                    document["auth"] = auth
                }
                try JSONSerialization.data(withJSONObject: document, options: .sortedKeys).write(to: file)
            case (false, "original"):
                try (certificate + Data("\n".utf8)).write(to: ca)
            case (false, _):
                try files.removeItem(at: ca)
                model.keepUpdate()
                try await until { !model.busy }
                XCTAssertEqual(model.issue, .outerCA)
                XCTAssertNotEqual(try library.load().selected?.preferred, true)
                XCTAssertFalse(model.canPrefer)
                try writePrivate(certificate, to: ca)
            }
            if credentials && phase == "update" {
                // No explicit review between a file replacement and the button.
                model.keepUpdate()
                try await until { !model.busy }
                XCTAssertNotEqual(try library.load().selected?.preferred, true)
                XCTAssertTrue(model.notice?.contains("new reply") == true)
                XCTAssertFalse(model.canPrefer)
            }
            try await recheck()
            XCTAssertFalse(model.canPrefer, "Changed or previously missing materials need a new reply")
            XCTAssertEqual(model.catalog.selected?.lastLocalReply, history)
            XCTAssertTrue(model.hasReport)
            XCTAssertTrue(try Data(contentsOf: index) == recorded)
        }
        try await until { !peer.isRunning }
        XCTAssertEqual(peer.terminationStatus, 0)
    }

    private func checkCredentialSwitch(_ model: ClientModel, at boundary: Date, library: ProfileLibrary) async throws {
        let phase = model.phase
        if phase == .running { model.refresh() }
        try await until { model.canPrefer && model.report?.activity.udpFirstDelivery != nil }
        let history = try XCTUnwrap(model.catalog.selected?.lastLocalReply)
        // Advance only the eligibility check. The peer, clocks and saved bytes stay unchanged.
        model.checkCredentialSchedule(at: boundary.addingTimeInterval(-1))
        XCTAssertTrue(model.canPrefer)
        model.checkCredentialSchedule(at: boundary)
        XCTAssertTrue(model.credentialChanged)
        XCTAssertFalse(model.canPrefer)
        XCTAssertTrue(model.requiresNewTrial)
        model.checkCredentialSchedule(at: boundary.addingTimeInterval(-1))
        XCTAssertFalse(model.canPrefer, "A clock rollback cannot restore a discarded trial")
        if phase == .running {
            let reading = try XCTUnwrap(model.sample)
            model.refresh()
            try await until { model.sample != reading }
            XCTAssertTrue(model.requiresNewTrial, "A later status from the old run cannot qualify it")
        }
        model.keepUpdate()
        try await until { !model.busy }
        XCTAssertEqual(model.phase, phase)
        XCTAssertEqual(model.catalog.selected?.lastLocalReply, history)
        XCTAssertNotEqual(try library.load().selected?.preferred, true)
        if phase == .running { await stop(model) }
        XCTAssertTrue(model.finalSample && model.hasReport)
        XCTAssertFalse(model.canPrefer, "The final report still belongs to the original run")
        XCTAssertNotNil(try library.load().selected?.lastLocalReply)
    }

    private func checkPreferenceConflict(_ model: ClientModel, library: ProfileLibrary) async throws {
        model.refresh()
        try await until { model.canPrefer && model.report?.activity.udpFirstDelivery != nil }
        let selected = try XCTUnwrap(model.catalog.selected)
        XCTAssertTrue(selected.isTrial)
        XCTAssertFalse(model.requiresNewTrial)
        let history = try XCTUnwrap(selected.lastLocalReply)
        let other = ClientModel(library: library)
        let name = selected.name + " renamed"
        other.rename(selected, to: name)
        XCTAssertNil(other.issue)
        let index = library.root.appending(path: "profiles.json")
        let backup = library.root.appending(path: "profiles.backup.json")
        let changed = try Data(contentsOf: index)
        let previous = try Data(contentsOf: backup)

        model.keepUpdate()
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .libraryChanged)
        XCTAssertFalse(model.canPrefer)
        XCTAssertTrue(model.requiresNewTrial)
        XCTAssertTrue(model.hasReport)
        model.keepUpdate()
        XCTAssertFalse(model.busy, "A stale confirmation must not start another check")
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .libraryChanged)
        if model.phase == .running {
            model.issue = nil  // Dismissing the warning does not repair a stale trial.
            XCTAssertTrue(model.requiresNewTrial)
            model.discover()
            XCTAssertEqual(model.catalog.selected?.name, selected.name)
            await stop(model)
        }
        XCTAssertFalse(model.canPrefer)
        XCTAssertTrue(model.canExportSummary)
        model.showLibrary = true
        model.discover()  // Check Again in Manage Profiles.
        model.showLibrary = false
        XCTAssertNil(model.issue)
        XCTAssertFalse(model.canPrefer)
        XCTAssertFalse(model.requiresNewTrial)
        XCTAssertTrue(model.canStart)
        XCTAssertEqual(model.catalog, other.catalog)
        XCTAssertEqual(model.catalog.selected?.name, name)
        XCTAssertEqual(model.catalog.selected?.lastLocalReply, history)
        XCTAssertNotEqual(model.catalog.selected?.preferred, true)
        XCTAssertTrue(try Data(contentsOf: index) == changed)
        XCTAssertTrue(try Data(contentsOf: backup) == previous)
    }
}
