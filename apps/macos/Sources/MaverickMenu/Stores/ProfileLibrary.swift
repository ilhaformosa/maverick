import Darwin
import Foundation

struct Profile: Codable, Identifiable, Sendable, Equatable {
    enum Source: String, Codable, Sendable {
        case yaml, portable
        var label: String { self == .yaml ? "Private YAML" : "Portable link" }
    }
    let id: UUID
    let name: String
    let source: Source
    let imported: Date
}

struct Catalog: Codable, Sendable, Equatable {
    var profiles: [Profile] = []
    var selectedID: Profile.ID?
    var previousID: Profile.ID?

    var selected: Profile? { profiles.first { $0.id == selectedID } }
    var previous: Profile? { profiles.first { $0.id == previousID } }

    var suggestedName: String {
        var number = profiles.count + 1
        while profiles.contains(where: {
            $0.name.localizedCaseInsensitiveCompare("Profile \(number)") == .orderedSame
        }) {
            number += 1
        }
        return "Profile \(number)"
    }

    func checkedName(_ raw: String) throws -> String {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...60).contains(name.count),
            !name.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
        else { throw LocalIssue.invalidName }
        guard !profiles.contains(where: { $0.name.localizedCaseInsensitiveCompare(name) == .orderedSame })
        else { throw LocalIssue.duplicateName }
        return name
    }

    mutating func select(_ id: Profile.ID?) throws {
        guard id != selectedID else { return }
        guard id == nil || profiles.contains(where: { $0.id == id }) else { throw LocalIssue.library }
        if let selectedID { previousID = selectedID }
        if previousID == id { previousID = nil }
        selectedID = id
    }
}

enum ImportSource: Sendable {
    case yaml(URL)
    case link(Data, credential: URL, issuer: URL?, origin: URL?)
}

struct Candidate: Sendable {
    fileprivate let root: URL
    fileprivate let id: UUID
    let source: Profile.Source
    let preview: Preview
    let duplicateName: String?
}

struct ProfileLibrary: Sendable {
    let root: URL
    let core: CoreProgram

    private var index: URL { root.appending(path: "profiles.json") }
    private var files: FileManager { .default }

    func directory(for profile: Profile) -> URL {
        root.appending(path: profile.id.uuidString, directoryHint: .isDirectory)
    }
    func client(for profile: Profile) -> URL { directory(for: profile).appending(path: "client.yaml") }

    func load() throws -> Catalog {
        guard files.fileExists(atPath: index.path) else { return Catalog() }
        do {
            let catalog = try JSONDecoder().decode(Catalog.self, from: Data(contentsOf: index))
            guard Set(catalog.profiles.map(\.id)).count == catalog.profiles.count,
                catalog.selected?.id == catalog.selectedID, catalog.previous?.id == catalog.previousID
            else { throw LocalIssue.library }
            return catalog
        } catch { throw LocalIssue.library }
    }

    func persist(_ catalog: Catalog) throws {
        do {
            let pending = root.appending(path: ".pending-" + UUID().uuidString)
            try writePrivate(JSONEncoder().encode(catalog), to: pending)
            defer { try? files.removeItem(at: pending) }
            guard rename(pending.path, index.path) == 0 else { throw LocalIssue.save }
        } catch { throw LocalIssue.save }
    }

    func prepare(_ input: ImportSource, comparing profiles: [Profile] = []) async throws -> Candidate {
        let id = UUID()
        let workspace = root.appending(path: ".review-" + id.uuidString, directoryHint: .isDirectory)
        let permissions: [FileAttributeKey: Any] = [.posixPermissions: 0o700]
        do {
            try files.createDirectory(at: root, withIntermediateDirectories: true, attributes: permissions)
            try files.createDirectory(
                at: workspace, withIntermediateDirectories: false, attributes: permissions)
        } catch { throw LocalIssue.library }
        do {
            let file: URL
            let source: Profile.Source
            switch input {
            case .yaml(let original):
                file = original
                source = .yaml
            case .link(let data, let credential, let issuer, let origin):
                file = workspace.appending(path: "import.yaml")
                try await core.importLink(
                    data, credential: credential, issuer: issuer, origin: origin, to: file)
                source = .portable
            }
            let preview = try await core.preview(file, stage: workspace.appending(path: "checked"))
            try Task.checkCancellation()
            // Compare staged bytes locally. Avoid retaining a separate identifier
            // derived from a credential or calling similar settings identical.
            let checked = workspace.appending(path: "checked")
            let match = profiles.first { profile in
                let installed = directory(for: profile)
                var names = ["client.yaml"]
                if preview.trust.outerCa { names.append("server.pem") }
                if preview.trust.originCa { names.append("origin.pem") }
                return names.allSatisfy { name in
                    files.contentsEqual(
                        atPath: checked.appending(path: name).path,
                        andPath: installed.appending(path: name).path)
                }
            }
            return Candidate(
                root: workspace, id: id, source: source, preview: preview,
                duplicateName: match?.name)
        } catch {
            try? files.removeItem(at: workspace)
            throw error
        }
    }

    func discard(_ candidate: Candidate) {
        // This private workspace belongs to this one preview. It never
        // contains the operator's originals or an installed profile.
        try? files.removeItem(at: candidate.root)
    }

    func save(_ candidate: Candidate, name: String, in catalog: Catalog) throws -> Catalog {
        let profile = Profile(
            id: candidate.id, name: try catalog.checkedName(name),
            source: candidate.source, imported: .now)
        var updated = catalog
        updated.profiles.append(profile)
        try updated.select(profile.id)
        do {
            try files.moveItem(at: candidate.root.appending(path: "checked"), to: directory(for: profile))
        } catch { throw LocalIssue.save }
        discard(candidate)
        // An interrupted index write leaves the previous selection readable.
        // Never unlink an installed revision or the user's input files.
        try persist(updated)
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
