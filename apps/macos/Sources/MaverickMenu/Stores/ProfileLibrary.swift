import Darwin
import Foundation

enum ImportSource: Sendable {
    case yaml(URL)
    case ports(Profile, Ports)
    case link(Data, credential: URL, issuer: URL?, origin: URL?)
}

struct ReviewWorkspace: Sendable {
    fileprivate let root: URL
    var checked: URL { root.appending(path: "checked", directoryHint: .isDirectory) }
    func discard() { try? FileManager.default.removeItem(at: root) }
}

struct Candidate: Sendable {
    let workspace: ReviewWorkspace
    var checked: URL { workspace.checked }
    let document: SessionDocument
    let id: UUID
    let source: Profile.Source
    let preview: Preview
    let localPorts: Ports?
    let updating: Profile?
    let previous: Preview?

    var certificates: [URL] {
        var files = [URL]()
        if preview.trust.outerCa { files.append(checked.appending(path: "server.pem")) }
        if preview.trust.originCa { files.append(checked.appending(path: "origin.pem")) }
        return files
    }
}

struct RecoveryCopy: Identifiable, Sendable, Equatable {
    let id: UUID
    let directory: URL
    let unfinished: Bool
    let date: Date?
    var file: URL { directory.appending(path: unfinished ? "checked/client.yaml" : "client.yaml") }
    var label: String { unfinished ? "Interrupted private copy" : "Unlisted profile" }
    var reviewable: Bool { FileManager.default.fileExists(atPath: file.path) }
}

struct RecoveryReview: Sendable {
    let copy: RecoveryCopy
    let catalog: Catalog
    let candidate: Candidate
}

struct ProfileLibrary: Sendable {
    let root: URL
    let core: CoreProgram

    private var index: URL { root.appending(path: "profiles.json") }
    private var backup: URL { root.appending(path: "profiles.backup.json") }
    private var files: FileManager { .default }

    func directory(for profile: Profile) -> URL {
        root.appending(path: profile.id.uuidString, directoryHint: .isDirectory)
    }
    #if DEBUG
        // Tests can also catch an attempted lookup that returns no data.
        var observeClientLookup: (@Sendable (UUID) -> Void)?
    #endif

    func client(for profile: Profile) -> URL {
        #if DEBUG
            observeClientLookup?(profile.id)
        #endif
        return directory(for: profile).appending(path: "client.yaml")
    }

    private func readIndex(_ file: URL) throws -> Catalog {
        // Read errors are not evidence of a malformed catalog.
        let bytes = try Data(contentsOf: file)
        do {
            let catalog = try JSONDecoder().decode(Catalog.self, from: bytes)
            guard Set(catalog.profiles.map(\.id)).count == catalog.profiles.count,
                catalog.selected?.id == catalog.selectedID, catalog.previous?.id == catalog.previousID,
                catalog.selected?.isArchived != true,
                catalog.profiles.allSatisfy({ $0.number > 0 && $0.number <= catalog.profiles.count })
            else { throw LocalIssue.library }
            return catalog
        } catch { throw LocalIssue.library }
    }

    func load() throws -> Catalog {
        try loadIfPresent() ?? Catalog()
    }

    // A missing folder looks empty, but unlike a readable index it
    // carries no decision to clear the previous selection.
    func loadIfPresent() throws -> Catalog? {
        do {
            return try readIndex(index)
        } catch CocoaError.fileReadNoSuchFile {
            let found = try discover(in: Catalog())
            if files.fileExists(atPath: backup.path) || !found.isEmpty {
                throw LocalIssue.missingIndex
            }
            return nil
        }
    }

    // Enumerating candidates does not read client files, register entries
    // or activate credentials. The user must request an offline review.
    func discover(in catalog: Catalog) throws -> [RecoveryCopy] {
        // An inaccessible parent can make fileExists report a missing library.
        guard Darwin.access(root.path, F_OK) == 0 else {
            if errno == ENOENT { return [] }
            throw LocalIssue.library
        }
        let properties: Set<URLResourceKey> = [.isDirectoryKey, .isSymbolicLinkKey, .creationDateKey]
        let directories = try files.contentsOfDirectory(at: root, includingPropertiesForKeys: Array(properties))
        let installed = Set(catalog.profiles.map(\.id))
        return directories.compactMap { url in
            let folder = url.lastPathComponent
            let preview = folder.hasPrefix(".review-")
            let name = preview ? String(folder.dropFirst(8)) : folder
            guard let id = UUID(uuidString: name), !installed.contains(id),
                let values = try? url.resourceValues(forKeys: properties),
                values.isDirectory == true, values.isSymbolicLink != true
            else { return nil }
            // A save moves the checked folder before replacing the index.
            // Its former preview can still exist after an interruption.
            if preview && files.fileExists(atPath: root.appending(path: id.uuidString).path) { return nil }
            let copy = RecoveryCopy(id: id, directory: url, unfinished: preview, date: values.creationDate)
            // A session review has only public certificates. Do not treat
            // it as a damaged index. Older partial imports may hold a YAML.
            if preview && !copy.reviewable && !files.fileExists(atPath: url.appending(path: "import.yaml").path) {
                return nil
            }
            return copy
        }.sorted { ($0.date ?? .distantPast) > ($1.date ?? .distantPast) }
    }

    var hasBackup: Bool { (try? readIndex(backup)) != nil }

    private func replace(_ file: URL, with data: Data) throws {
        let pending = root.appending(path: ".pending-" + UUID().uuidString)
        try writePrivate(data, to: pending)
        defer { try? files.removeItem(at: pending) }
        guard rename(pending.path, file.path) == 0 else { throw LocalIssue.save }
    }

    // A valid library may have been restored since the app last read it.
    // Check the previous catalog before rotating its backup or replacing it.
    func persist(_ catalog: Catalog, replacing expected: Catalog) throws {
        let previous: Catalog?
        do {
            previous = try readIndex(index)
        } catch CocoaError.fileReadNoSuchFile {
            previous = nil
        } catch { throw LocalIssue.save }
        if let previous {
            guard previous == expected else { throw LocalIssue.libraryChanged }
        } else {
            // A first save has already moved its own directory into place.
            guard expected == Catalog(), !files.fileExists(atPath: backup.path),
                try discover(in: catalog).isEmpty
            else { throw LocalIssue.libraryChanged }
        }
        do {
            let bytes = try JSONEncoder().encode(catalog)
            try replace(backup, with: JSONEncoder().encode(previous ?? catalog))
            try replace(index, with: bytes)
        } catch { throw LocalIssue.save }
    }

    func repair(fromBackup: Bool) throws -> Catalog {
        var restored = fromBackup ? try readIndex(backup) : Catalog()
        // Losing an index also loses confidence in its active selection.
        restored.selectedID = nil
        if !fromBackup, files.fileExists(atPath: backup.path) {
            // The first registration rotates the empty list into the usual
            // backup. Preserve the old index before committing that choice.
            let prior = root.appending(path: "profiles.before-repair-" + UUID().uuidString + ".json")
            try writePrivate(Data(contentsOf: backup), to: prior)
        }
        if files.fileExists(atPath: index.path) {
            let damaged = root.appending(path: "profiles.damaged-" + UUID().uuidString + ".json")
            try writePrivate(Data(contentsOf: index), to: damaged)
        }
        try replace(index, with: JSONEncoder().encode(restored))
        return restored
    }

    func register(_ review: RecoveryReview, name: String, in catalog: Catalog) async throws -> Catalog {
        let copy = review.copy
        var updated = catalog
        guard catalog == review.catalog, !catalog.profiles.contains(where: { $0.id == copy.id }) else {
            throw LocalIssue.libraryChanged
        }
        let profile = Profile(
            id: copy.id, name: try catalog.checkedName(name), source: .yaml, imported: copy.date ?? .now,
            recovered: true)
        guard copy.reviewable else { throw LocalIssue.missingClient }
        let installed: Catalog
        do {
            installed = try readIndex(index)
        } catch CocoaError.fileReadNoSuchFile {
            throw LocalIssue.missingIndex
        } catch { throw LocalIssue.save }
        guard installed == catalog else { throw LocalIssue.libraryChanged }
        try Task.checkCancellation()
        updated.profiles.append(profile)
        if copy.unfinished {
            try files.moveItem(at: copy.file.deletingLastPathComponent(), to: directory(for: profile))
        }
        do {
            // Moving a recovered folder can change what a relative CA
            // path resolves to. Recheck at its actual destination before
            // indexing it. The original files stay byte-for-byte intact.
            let current = try await prepare(.yaml(client(for: profile)))
            defer { discard(current) }
            guard review.candidate.document == current.document,
                matchingCertificates(review.candidate, in: current.checked)
            else { throw LocalIssue.recoveryChanged }
            try Task.checkCancellation()
            try persist(updated, replacing: catalog)
        } catch {
            if copy.unfinished {
                try? files.moveItem(at: directory(for: profile), to: copy.file.deletingLastPathComponent())
            }
            throw error
        }
        return updated
    }

    func prepare(
        _ input: ImportSource, updating: Profile? = nil, applyingPreferences: Bool = false, showPins: Bool = true,
        matchesPortBase: (@MainActor @Sendable (Candidate) async throws -> Bool)? = nil,
        progress: (@MainActor @Sendable (String) -> Void)? = nil
    ) async throws -> Candidate
    {
        let id = UUID()
        let workspace = root.appending(path: ".review-" + id.uuidString, directoryHint: .isDirectory)
        let permissions: [FileAttributeKey: Any] = [.posixPermissions: 0o700]
        do {
            if !files.fileExists(atPath: root.path) {
                try files.createDirectory(at: root, withIntermediateDirectories: true, attributes: permissions)
            }
            try files.createDirectory(
                at: workspace, withIntermediateDirectories: false, attributes: permissions)
        } catch { throw LocalIssue.library }
        do {
            let source: Profile.Source
            var localPorts: Ports?
            switch input {
            case .ports(let original, let ports):
                localPorts = ports
                guard original.id == updating?.id else { throw LocalIssue.libraryChanged }
                source = original.source
            case .yaml: source = .yaml
            case .link: source = .portable
            }
            var previous: Preview?
            if let updating, !applyingPreferences {
                await progress?("Checking the selected revision…")
                try Task.checkCancellation()
                do {
                    // The helper compares ports against today's file. Check
                    // that file against the user's earlier review first.
                    if case .ports = input, let matchesPortBase {
                        let base = try await prepareRun(updating, showPins: true)
                        defer { discard(base) }
                        guard try await matchesPortBase(base) else { throw LocalIssue.reviewChanged }
                        previous = base.preview
                    } else {
                        previous = try await preview(updating, showPins: true)
                    }
                } catch is CancellationError {
                    throw CancellationError()
                } catch LocalIssue.reviewChanged {
                    throw LocalIssue.reviewChanged
                } catch { throw LocalIssue.comparison }
            }
            if case .ports(_, let ports) = input, let previous, Ports(previous.identity.listeners) == ports {
                throw LocalIssue.unchangedPorts
            }
            await progress?(updating == nil ? "Checking the handoff…" : "Comparing the proposed settings…")
            try Task.checkCancellation()
            let checked = workspace.appending(path: "checked")
            let (preview, document) = try await core.prepare(
                input, stage: checked, previous: updating.map(client(for:)), compare: !applyingPreferences,
                showPins: showPins)
            if let localPorts, Ports(preview.identity.listeners) != localPorts {
                throw LocalIssue.preservation
            }
            try Task.checkCancellation()
            return Candidate(
                workspace: ReviewWorkspace(root: workspace), document: document, id: id, source: source,
                preview: preview,
                localPorts: localPorts, updating: updating, previous: previous)
        } catch {
            try? files.removeItem(at: workspace)
            throw error
        }
    }

    // Start the exact frame and public certificates reviewed here, even for
    // a recovered copy with a different CA filename or saved local ports.
    func prepareRun(_ profile: Profile, showPins: Bool = false) async throws -> Candidate {
        if let ports = profile.localPorts {
            return try await prepare(.ports(profile, ports), updating: profile, applyingPreferences: true)
        }
        let file = client(for: profile)
        guard files.isReadableFile(atPath: file.path) else { throw LocalIssue.missingClient }
        return try await prepare(.yaml(file), showPins: showPins)
    }

    func preview(_ profile: Profile, showPins: Bool = false) async throws -> Preview {
        if profile.localPorts != nil {
            let review = try await prepareRun(profile)
            defer { discard(review) }
            return review.preview
        }
        return try await core.preview(client(for: profile), showPins: showPins)
    }

    func checkSelection(_ profile: Profile, matching candidate: Candidate?) async throws -> (Preview, SessionDocument.Trial) {
        let review = try await prepareRun(profile, showPins: true)
        defer { discard(review) }
        if let candidate, !matches(candidate, profile) { throw LocalIssue.matchChanged }
        return (review.preview, try SessionDocument.Trial(review))
    }

    // Compare only after selection of a full file save. Neither ordinary
    // preview nor one-time use takes a catalog or scans installed documents.
    func duplicate(for candidate: Candidate, in catalog: Catalog) async -> Profile? {
        for profile in catalog.active {
            if Task.isCancelled { break }
            if matches(candidate, profile) { return profile }
        }
        return nil
    }

    private func matches(_ candidate: Candidate, _ profile: Profile) -> Bool {
        candidate.document.matches(client(for: profile))
            && matchingCertificates(candidate, in: directory(for: profile))
    }

    private func matchingCertificates(_ candidate: Candidate, in directory: URL) -> Bool {
        candidate.certificates.allSatisfy { file in
            files.contentsEqual(atPath: file.path, andPath: directory.appending(path: file.lastPathComponent).path)
        }
    }

    func discard(_ candidate: Candidate) {
        // This private workspace belongs to this one preview. It never
        // contains the operator's originals or an installed profile.
        candidate.workspace.discard()
    }

    func save(_ candidate: Candidate, name: String, in catalog: Catalog) throws -> Catalog {
        var profile = Profile(
            id: candidate.id, name: try catalog.checkedName(name),
            source: candidate.source, imported: .now)
        if let parent = candidate.updating {
            profile.trial = true
            profile.family = parent.group
            profile.revision = (catalog.revisions(of: parent).first?.number ?? 0) + 1
        }
        var updated = catalog
        updated.profiles.append(profile)
        try updated.select(profile.id)
        // Refuse a stale import before writing even a temporary credential.
        guard try load() == catalog else { throw LocalIssue.libraryChanged }
        // Only an explicit save can create a client file. Remove this new
        // file on a failed move or a successful rollback, allowing a retry.
        let client = candidate.checked.appending(path: "client.yaml")
        try candidate.document.save(to: client)
        do {
            try files.moveItem(at: candidate.checked, to: directory(for: profile))
        } catch {
            try? files.removeItem(at: client)
            throw LocalIssue.save
        }
        do {
            try persist(updated, replacing: catalog)
        } catch {
            // Keep a retryable preview. A second failure leaves an unlisted
            // revision that recovery can find without deleting either copy.
            if (try? files.moveItem(at: directory(for: profile), to: candidate.checked)) != nil {
                try? files.removeItem(at: client)
            }
            throw error
        }
        discard(candidate)
        return updated
    }
}

// Both the local index and manual summaries must be owner-only even when
// the app is launched by Finder, outside a restrictive shell environment.
func writePrivate(_ data: Data, to file: URL) throws {
    let fd = file.withUnsafeFileSystemRepresentation { path in
        guard let path else { return Int32(-1) }
        return Darwin.open(path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
    }
    guard fd >= 0 else { throw LocalIssue.save }
    let output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    do {
        try output.write(contentsOf: data)
        try output.close()
    } catch {
        try? FileManager.default.removeItem(at: file)
        throw LocalIssue.save
    }
}
