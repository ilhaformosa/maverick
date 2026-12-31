import Foundation
import XCTest

@testable import MaverickMenu

extension ClientTests {
    func testStartingEmptyPreservesThePreviousBackupAcrossRegistration() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let draft = try await library.prepare(.yaml(fixture.yaml))
        let first = try library.save(draft, name: "First", in: Catalog())
        let original = try XCTUnwrap(first.selected)
        let next = try await library.prepare(.yaml(fixture.yaml), updating: original)
        let family = try library.save(next, name: "Trial", in: first)
        var renamed = family
        try renamed.change(original.id) { $0.name = "Renamed" }
        try library.persist(renamed, replacing: family)
        let files = FileManager.default
        let backup = library.root.appending(path: "profiles.backup.json")
        let previous = try Data(contentsOf: backup)
        let bodies = try family.profiles.map { try Data(contentsOf: library.client(for: $0)) }
        try files.removeItem(at: library.root.appending(path: "profiles.json"))
        let model = ClientModel(library: library)
        XCTAssertEqual(model.libraryWarning, .missingIndex)
        model.repair(fromBackup: false)
        XCTAssertEqual(model.recovery.count, 2)
        let copy = try XCTUnwrap(model.recovery.first { $0.id == original.id })
        model.inspect(copy)
        try await until { !model.busy }
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertNil(model.catalog.selected)
        XCTAssertEqual(model.recovery.map(\.id), [try XCTUnwrap(family.selectedID)])
        XCTAssertTrue(try Data(contentsOf: backup) != previous)
        let preserved = try files.contentsOfDirectory(atPath: library.root.path)
            .filter { $0.hasPrefix("profiles.before-repair-") }
        XCTAssertEqual(preserved.count, 1)
        let file = library.root.appending(path: try XCTUnwrap(preserved.first))
        XCTAssertTrue(try Data(contentsOf: file) == previous)
        XCTAssertEqual(try files.attributesOfItem(atPath: file.path)[.posixPermissions] as? Int, 0o600)
        XCTAssertEqual(try JSONDecoder().decode(Catalog.self, from: previous), family)
        for (profile, bytes) in zip(family.profiles, bodies) {
            XCTAssertTrue(try Data(contentsOf: library.client(for: profile)) == bytes)
        }
    }

    func testIndexAloneCannotRecoverAProfileOrStartIt() async throws {
        let fixture = try LocalFixture()
        let source = fixture.library
        let draft = try await source.prepare(.yaml(fixture.yaml))
        let catalog = try source.save(draft, name: "Original", in: Catalog())
        let profile = try XCTUnwrap(catalog.selected)
        let original = try Data(contentsOf: source.client(for: profile))
        let destination = ProfileLibrary(root: fixture.folder.appending(path: "Restore"), core: fixture.core)
        let files = FileManager.default
        try files.createDirectory(at: destination.root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        try files.copyItem(
            at: source.root.appending(path: "profiles.json"), to: destination.root.appending(path: "profiles.backup.json"))
        let model = ClientModel(library: destination)
        model.repair(fromBackup: true)
        XCTAssertEqual(model.catalog.profiles, catalog.profiles)
        XCTAssertNil(model.catalog.selected)
        model.select(profile, confirmed: true)
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .missingClient)
        XCTAssertNil(model.catalog.selected)
        XCTAssertNil(model.preview)
        try files.copyItem(at: source.directory(for: profile), to: destination.directory(for: profile))
        model.select(profile, confirmed: true)
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertEqual(model.catalog.selectedID, profile.id)
        XCTAssertNotNil(model.preview)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertNil(model.report)
        XCTAssertTrue(try Data(contentsOf: source.client(for: profile)) == original)
        XCTAssertEqual(try source.load(), catalog)
    }

    func testRecoveryRequiresTheReviewedMaterialAndList() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let draft = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(draft, name: "Installed", in: Catalog())
        let id = try XCTUnwrap(saved.selectedID)
        let pending = try await library.prepare(.yaml(fixture.yaml))
        try pending.document.save(to: pending.checked.appending(path: "client.yaml"))
        let model = ClientModel(library: library)
        let copy = try XCTUnwrap(model.recovery.first)
        let original = try String(contentsOf: copy.file, encoding: .utf8)
        let changed = original.replacingOccurrences(of: "localhost", with: "other.invalid")
        XCTAssertTrue(changed != original)
        model.inspect(copy)
        try await until { !model.busy }
        XCTAssertNotNil(model.recoveryPreview)
        try changed.write(to: copy.file, atomically: false, encoding: .utf8)
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .recoveryChanged)
        XCTAssertNil(model.recoveryPreview)
        XCTAssertEqual(try library.load(), saved)
        XCTAssertTrue(try String(contentsOf: copy.file, encoding: .utf8) == changed)

        model.inspect(copy)
        try await until { !model.busy }
        var restored = saved
        try restored.change(id) { $0.name = "Restored while reviewing" }
        try library.persist(restored, replacing: saved)
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .libraryChanged)
        XCTAssertNil(model.recoveryPreview)
        XCTAssertEqual(try library.load(), restored)
        XCTAssertTrue(copy.reviewable)
        model.discover()
        model.inspect(copy)
        try await until { !model.busy }
        model.retain(try XCTUnwrap(model.catalog.selected))
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .libraryChanged)
        XCTAssertEqual(model.catalog.profiles.count, 1)
        XCTAssertEqual(model.catalog.selectedID, id)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertTrue(model.libraryNeedsReload)
        XCTAssertFalse(model.canManage)
        model.discover()
        XCTAssertTrue(model.canManage)
        XCTAssertEqual(model.catalog, try library.load())

        let before = try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted()
        model.inspect(copy)
        try await until { !model.busy }
        XCTAssertFalse(model.canQuitNow)
        await model.shutdown()
        XCTAssertNil(model.recoveryPreview)
        XCTAssertTrue(model.canQuitNow)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted(), before)
        XCTAssertTrue(try String(contentsOf: copy.file, encoding: .utf8) == changed)
    }

    func testCheckAgainAndPendingRepairKeepARestoredIndex() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let draft = try await library.prepare(.yaml(fixture.yaml))
        let original = try library.save(draft, name: "Original", in: Catalog())
        var current = original
        let id = try XCTUnwrap(current.selectedID)
        try current.change(id) { $0.name = "Current" }
        try library.persist(current, replacing: original)
        let index = library.root.appending(path: "profiles.json")
        let backup = library.root.appending(path: "profiles.backup.json")
        let valid = try Data(contentsOf: index)
        let older = try Data(contentsOf: backup)
        let names = try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted()
        try Data("interrupted".utf8).write(to: index)
        let retry = ClientModel(library: library)
        let pending = ClientModel(library: library)
        retry.discover()
        XCTAssertFalse(retry.libraryReady)
        XCTAssertEqual(retry.libraryWarning, .library)
        XCTAssertEqual(retry.recovery.map(\.id), [id])

        // Access returns either before Check Again or with the confirmation already open.
        try valid.write(to: index)
        retry.discover()
        pending.repair(fromBackup: true)
        for model in [retry, pending] {
            XCTAssertTrue(model.libraryReady)
            XCTAssertNil(model.libraryWarning)
            XCTAssertTrue(model.recovery.isEmpty)
            XCTAssertEqual(model.catalog, current)
            XCTAssertNil(model.preview)
            XCTAssertEqual(model.phase, .stopped)
        }
        XCTAssertTrue(try Data(contentsOf: index) == valid)
        XCTAssertTrue(try Data(contentsOf: backup) == older)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: library.root.path).sorted(), names)
    }

    func testRestoredLibrarySurvivesUnrefreshedSaveAndStart() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let empty = ClientModel(library: library)
        XCTAssertTrue(empty.libraryReady)
        XCTAssertTrue(empty.catalog.profiles.isEmpty)

        // A valid folder returns after an empty launch. A second window
        // still remembers its earlier selection.
        let first = try await library.prepare(.yaml(fixture.yaml))
        let prior = try library.save(first, name: "Original", in: Catalog())
        let stale = ClientModel(library: library)
        let next = try await library.prepare(.yaml(fixture.yaml))
        let both = try library.save(next, name: "Restored", in: prior)
        var restored = both
        let id = try XCTUnwrap(restored.selectedID)
        try restored.change(id) { $0.localPorts = Ports(socks: 0, http: 0, dns: nil) }
        try library.persist(restored, replacing: both)
        let index = library.root.appending(path: "profiles.json")
        let backup = library.root.appending(path: "profiles.backup.json")
        let valid = try Data(contentsOf: index)
        let savedBackup = try Data(contentsOf: backup)

        empty.beginImport()
        empty.prepare(.yaml(fixture.yaml))
        try await until { !empty.busy }
        XCTAssertFalse(empty.save(name: "Unexpected"))
        XCTAssertEqual(empty.issue, .libraryChanged)
        let pending = try XCTUnwrap(empty.candidate)
        XCTAssertFalse(FileManager.default.fileExists(atPath: pending.checked.appending(path: "client.yaml").path))
        empty.endImport()
        empty.discover()
        XCTAssertEqual(empty.catalog, restored)
        XCTAssertTrue(empty.recovery.isEmpty)
        XCTAssertNil(empty.issue)
        XCTAssertEqual(empty.phase, .stopped)
        XCTAssertNil(empty.preview)

        stale.start()
        try await until { !stale.busy }
        XCTAssertEqual(stale.phase, .stopped)
        XCTAssertEqual(stale.issue, .libraryChanged)
        await stale.shutdown()
        XCTAssertTrue(try Data(contentsOf: index) == valid)
        XCTAssertTrue(try Data(contentsOf: backup) == savedBackup)
    }

    func testDirectoryRetryClearsOnlyTheLibraryWarning() throws {
        let fixture = try LocalFixture()
        let root = fixture.library.root
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try fixture.library.persist(Catalog(), replacing: Catalog())
        let model = ClientModel(library: fixture.library)
        let copy = root.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
        model.discover()
        XCTAssertEqual(model.recovery.count, 1)
        let parked = fixture.folder.appending(path: "parked")
        try FileManager.default.moveItem(at: root, to: parked)
        try Data().write(to: root)
        model.discover()
        XCTAssertEqual(model.libraryWarning, .library)
        XCTAssertTrue(model.recovery.isEmpty)
        let reopening = ClientModel(library: fixture.library)
        XCTAssertTrue(reopening.libraryAccessFailed)
        reopening.repair(fromBackup: false)
        XCTAssertNil(reopening.issue, "Wait for folder access before attempting repair")
        model.issue = .timeout
        try FileManager.default.removeItem(at: root)
        try FileManager.default.moveItem(at: parked, to: root)
        model.discover()
        XCTAssertFalse(model.libraryAccessFailed)
        XCTAssertNil(model.libraryWarning)
        XCTAssertEqual(model.recovery.count, 1)
        XCTAssertEqual(model.issue, .timeout)
    }

    func testRepairRetryClearsTheFailedSave() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let draft = try await library.prepare(.yaml(fixture.yaml))
        let saved = try library.save(draft, name: "Original", in: Catalog())
        let index = library.root.appending(path: "profiles.json")
        try FileManager.default.removeItem(at: index)
        try FileManager.default.createDirectory(at: index, withIntermediateDirectories: false)
        let model = ClientModel(library: library)
        XCTAssertTrue(model.libraryAccessFailed)
        model.repair(fromBackup: false)
        XCTAssertFalse(model.libraryReady)
        XCTAssertNil(model.issue, "An unreadable index must not be repaired")
        try FileManager.default.removeItem(at: index)
        try Data("invalid".utf8).write(to: index)
        model.discover()
        XCTAssertFalse(model.libraryAccessFailed)
        XCTAssertFalse(model.libraryReady)

        // Only this fixture owns the folder. The backup stays readable.
        let files = FileManager.default
        let original = try files.attributesOfItem(atPath: library.root.path)[.posixPermissions]
        let permissions = try XCTUnwrap(original)
        defer { try? files.setAttributes([.posixPermissions: permissions], ofItemAtPath: library.root.path) }
        try files.setAttributes([.posixPermissions: 0o500], ofItemAtPath: library.root.path)
        model.repair(fromBackup: true)
        XCTAssertFalse(model.libraryReady)
        XCTAssertEqual(model.issue, .save)
        try files.setAttributes([.posixPermissions: permissions], ofItemAtPath: library.root.path)
        model.repair(fromBackup: true)
        XCTAssertTrue(model.libraryReady)
        XCTAssertNil(model.issue)
        XCTAssertEqual(model.message, model.notice)
        XCTAssertNotNil(model.notice)
        XCTAssertNil(model.catalog.selected)
        XCTAssertEqual(model.catalog.profiles, saved.profiles)
        XCTAssertEqual(try library.load(), model.catalog)
    }

    func testInterruptedCopyReviewShowsPinsAndRetriesRegistration() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let pin = "sha256/" + String(repeating: "A", count: 43)  // Synthetic public pin.
        let pinned = try String(contentsOf: fixture.yaml, encoding: .utf8)
            .replacingOccurrences(of: "cert_pin: null", with: "cert_pin: \(pin)")
        try pinned.write(to: fixture.yaml, atomically: false, encoding: .utf8)
        let draft = try await library.prepare(.yaml(fixture.yaml))
        try draft.document.save(to: draft.checked.appending(path: "client.yaml"))
        let model = ClientModel(library: library)
        model.repair(fromBackup: false)
        let copy = try XCTUnwrap(model.recovery.first)
        let bytes = try Data(contentsOf: copy.file)
        let index = library.root.appending(path: "profiles.json")
        let empty = try Data(contentsOf: index)
        model.inspect(copy)
        try await until { !model.busy }
        XCTAssertEqual(model.recoveryPreview?.identity.serverPin, pin)
        model.cancelRecovery()
        XCTAssertNil(model.recoveryPreview)
        XCTAssertTrue(try Data(contentsOf: index) == empty)
        XCTAssertTrue(try Data(contentsOf: copy.file) == bytes)

        model.inspect(copy)
        try await until { !model.busy }
        try Data().write(to: index)
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertEqual(model.issue, .save)
        XCTAssertTrue(model.catalog.profiles.isEmpty)
        XCTAssertEqual(model.recovery.map(\.id), [copy.id])
        XCTAssertTrue(try Data(contentsOf: copy.file) == bytes)
        try empty.write(to: index)
        model.register(name: "Recovered")
        try await until { !model.busy }
        XCTAssertNil(model.issue)
        XCTAssertTrue(model.recovery.isEmpty)
        XCTAssertNil(model.catalog.selectedID)
        XCTAssertEqual(model.phase, .stopped)
        let registered = try XCTUnwrap(try library.load().profiles.first)
        XCTAssertEqual(registered.id, copy.id)
        XCTAssertTrue(try Data(contentsOf: library.client(for: registered)) == bytes)
        model.select(registered, confirmed: true)
        try await until { !model.busy }
        XCTAssertEqual(model.preview?.identity.serverPin, pin)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertFalse(model.hasReport)
    }
}

extension ContractTests {
    func testArchiveAndVisibleMovesPreserveFamilyPositions() throws {
        let a = Profile(id: UUID(), name: "A", source: .yaml, imported: .now)
        let b = Profile(id: UUID(), name: "B", source: .yaml, imported: .now)
        let trial = Profile(
            id: UUID(), name: "A2", source: .yaml, imported: .now, family: a.id, revision: 2, trial: true)
        let c = Profile(id: UUID(), name: "C", source: .yaml, imported: .now)
        var catalog = Catalog(profiles: [a, b, trial, c], selectedID: trial.id)
        try catalog.change(a.id) { $0.archived = true }
        XCTAssertEqual(catalog.sidebar, [trial, b, c])
        catalog.move(b, by: 1)
        try catalog.change(c.id) { $0.archived = true }
        catalog.move(b, by: -1)
        XCTAssertEqual(catalog.sidebar, [b, trial])
        let data = try JSONEncoder().encode(catalog)
        catalog = try JSONDecoder().decode(Catalog.self, from: data)
        try catalog.change(c.id) { $0.archived = false }
        try catalog.change(a.id) { $0.archived = false }
        XCTAssertEqual(catalog.sidebar.map(\.id), [b.id, c.id, trial.id])
        XCTAssertEqual(catalog.selectedID, trial.id)
        XCTAssertEqual(catalog.revisions(of: a).map(\.id), [trial.id, a.id])
    }
}

extension ClientTests {
    func testImportingAnUpdateChecksTheLastReviewBeforeComparing() async throws {
        let fixture = try LocalFixture()
        let replacement = try LocalFixture()
        let library = fixture.library
        let model = ClientModel(library: library)
        model.prepare(.yaml(fixture.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.save(name: "Reviewed"))
        let saved = try XCTUnwrap(model.catalog.selected)
        let file = library.client(for: saved)
        let original = try Data(contentsOf: file)
        let changed = try Data(contentsOf: replacement.yaml)
        XCTAssertFalse(original == changed)
        try changed.write(to: file)

        // Comparing B with the B now on disk must not describe it as unchanged from A.
        model.beginImport(updating: saved)
        model.prepare(.yaml(replacement.yaml))
        try await until { !model.busy }
        XCTAssertNil(model.candidate?.id)
        XCTAssertEqual(model.issue, .reviewChanged)
        XCTAssertTrue(model.needsStartReview)
        await model.cancelImport()
        model.endImport()
        XCTAssertFalse(model.canStart)
        XCTAssertFalse(model.canPrefer)
        XCTAssertEqual(try library.load(), model.catalog)
        XCTAssertTrue(try Data(contentsOf: file) == changed)

        model.reviewCurrent()
        try await until { !model.busy }
        XCTAssertTrue(model.canStart)
        model.beginImport(updating: saved)
        model.prepare(.yaml(replacement.yaml))
        try await until { !model.busy }
        XCTAssertTrue(model.candidate?.preview.identity.changes?.isEmpty == true)
        await model.cancelImport()
        model.endImport()
        XCTAssertTrue(model.canStart)
    }

    func testIndexBackupExplainsWhenArchivedEntriesCanReappear() async throws {
        let fixture = try LocalFixture()
        let library = fixture.library
        let draft = try await library.prepare(.yaml(fixture.yaml))
        let catalog = try library.save(draft, name: "Earlier", in: Catalog())
        let item = try XCTUnwrap(catalog.selected)
        let model = ClientModel(library: library)
        model.archive(item, archived: true)
        XCTAssertTrue(model.catalog.sidebar.isEmpty)
        let index = library.root.appending(path: "profiles.json")
        try Data().write(to: index)
        model.discover()
        XCTAssertFalse(model.libraryReady)
        model.repair(fromBackup: true)
        XCTAssertTrue(model.libraryReady)
        XCTAssertEqual(model.catalog.sidebar.map(\.id), [item.id])
        XCTAssertNil(model.catalog.selectedID)
        XCTAssertFalse(model.canPrefer)
        XCTAssertFalse(model.canStart)
        XCTAssertEqual(model.phase, .stopped)
        XCTAssertTrue(model.notice?.contains("backup") == true)
        XCTAssertTrue(model.notice?.contains("archived") == true)
    }
}
