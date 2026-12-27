import Darwin
import Foundation

struct CoreProgram: Sendable {
    let executable: URL
    let version: String

    static func bundled(in bundle: Bundle = .main) -> Self {
        Self(
            executable: bundle.bundleURL.appending(path: "Contents/Helpers/maverick"),
            version: bundle.object(forInfoDictionaryKey: "MaverickCoreVersion") as? String ?? "")
    }

    func process(_ arguments: [String], directory: URL) throws -> Process {
        guard FileManager.default.isExecutableFile(atPath: executable.path) else { throw LocalIssue.missing }
        guard !version.isEmpty else { throw LocalIssue.incompatible }
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.currentDirectoryURL = directory
        process.environment = ["LC_ALL": "C", "TMPDIR": FileManager.default.temporaryDirectory.path]
        process.standardError = FileHandle.nullDevice
        return process
    }

    struct Response: Sendable {
        let success: Bool
        let data: Data
        let document: SessionDocument?
    }

    // Offline helpers produce one response. Bound the whole exchange,
    // including input and waiting for exit, without blocking the main actor.
    func command(
        _ arguments: [String], directory: URL, input: Data? = nil,
        limit: Duration = .seconds(12), session: Bool = false
    ) async throws -> Response {
        let child = try process(arguments, directory: directory)
        return try await withThrowingTaskGroup(of: Response.self) { tasks in
            tasks.addTask {
                try await Task.sleep(for: limit)
                throw LocalIssue.timeout
            }
            tasks.addTask(priority: .userInitiated) {
                try await withTaskCancellationHandler {
                    let output = Pipe()
                    child.standardOutput = output
                    let channel = session ? try ReviewChannel() : nil
                    var writer: FileHandle?
                    if let channel {
                        child.standardInput = channel.child
                    } else {
                        let source = Pipe()
                        child.standardInput = source
                        writer = source.fileHandleForWriting
                        try writer?.prepareForChild()
                    }
                    try Task.checkCancellation()
                    try child.run()
                    do {
                        try Task.checkCancellation()
                        let document = try channel?.exchange(input)
                        if let input { try writer?.write(contentsOf: input) }
                        try writer?.close()
                        let data = try output.fileHandleForReading.readToEnd() ?? Data()
                        child.waitUntilExit()
                        try Task.checkCancellation()
                        return Response(success: child.terminationStatus == 0, data: data, document: document)
                    } catch {
                        try? writer?.close()
                        child.stopUnresponsiveHelper()
                        child.waitUntilExit()
                        try Task.checkCancellation()
                        throw LocalIssue.unavailable
                    }
                } onCancel: {
                    child.stopUnresponsiveHelper()
                }
            }
            defer { tasks.cancelAll() }
            guard let result = try await tasks.next() else { throw LocalIssue.unavailable }
            try Task.checkCancellation()
            return result
        }
    }

    private func doctor(
        _ args: [String], in directory: URL, link: Data? = nil, session: Bool = false
    ) async throws -> (CheckResult, SessionDocument?) {
        // The full loopback doctor has its own 90-second deadline.
        let response = try await command(
            ["doctor", "--json"] + args, directory: directory, input: link,
            limit: .seconds(args.isEmpty ? 100 : 12), session: session)
        guard let record = try? JSONDecoder.maverick.decode(CheckResult.self, from: response.data),
            record.ok == response.success
        else { throw LocalIssue.incompatible }
        return (record, response.document)
    }

    func practiceResult() async throws -> CheckResult {
        try await doctor([], in: FileManager.default.temporaryDirectory).0
    }

    func practice() async throws {
        try validatePractice(await practiceResult())
    }

    func validatePractice(_ record: CheckResult) throws {
        try record.validate(version, kind: "loopback")
        guard let checks = record.paths, PathResult.complete(checks) else { throw LocalIssue.incompatible }
    }

    func preview(_ file: URL, showPins: Bool = false) async throws -> Preview {
        // With only an index, the child's working directory can itself be
        // missing. Identify the incomplete profile before launching it.
        guard FileManager.default.isReadableFile(atPath: file.path) else { throw LocalIssue.missingClient }
        var options = ["--private-preview", "-c", "./" + file.lastPathComponent]
        if showPins { options.append("--show-certificate-pins") }
        let (record, _) = try await doctor(options, in: file.deletingLastPathComponent())
        return try Preview(record, version: version, staged: false)
    }

    func prepare(
        _ source: ImportSource, stage: URL, previous: URL?, compare: Bool = true, showPins: Bool = true
    ) async throws -> (Preview, SessionDocument) {
        var options = ["--private-preview", "--stage", stage.path, "--session-preview"]
        if showPins { options.append("--show-certificate-pins") }
        var directory = stage.deletingLastPathComponent()
        var link: Data?
        var ports: Ports?
        switch source {
        case .yaml(let file):
            directory = file.deletingLastPathComponent()
            options += ["-c", "./" + file.lastPathComponent]
        case .ports(_, let changes):
            guard let previous else { throw LocalIssue.comparison }
            guard FileManager.default.isReadableFile(atPath: previous.path) else { throw LocalIssue.missingClient }
            directory = previous.deletingLastPathComponent()
            options += ["-c", "client.yaml"]
            ports = changes
        case .link(let data, let credential, let issuer, let origin):
            link = try normalizedLink(data)
            options += ["--credential-file", credential.path]
            if let issuer { options += ["--ca-cert", issuer.path] }
            if let origin { options += ["--origin-ca", origin.path] }
        }
        if compare, let previous { options += ["--compare-with", previous.path] }
        if let ports {
            options += ["--socks-port", String(ports.socks)]
            if let port = ports.http { options += ["--http-port", String(port)] }
            if let port = ports.dns { options += ["--dns-port", String(port)] }
        }
        let (record, document) = try await doctor(options, in: directory, link: link, session: true)
        let preview = try Preview(record, version: version, staged: true)
        guard record.sessionFrame == 1, let document,
            !compare || previous == nil || preview.identity.changes != nil
        else { throw LocalIssue.incompatible }
        return (preview, document)
    }

    private func normalizedLink(_ data: Data) throws -> Data {
        guard data.count <= 16 * 1024 + 2,
            let link = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
            link.hasPrefix("maverick://profile/v2?")
        else { throw LocalIssue.link }
        return Data(link.utf8)
    }

    func linkRequirements(_ data: Data) async throws -> LinkRequirements {
        let response = try await command(
            ["config-uri", "import", "--uri", "-", "--json"],
            directory: FileManager.default.temporaryDirectory, input: normalizedLink(data))
        guard let result = try? JSONDecoder.maverick.decode(PortableResult.self, from: response.data),
            result.interface == 1, result.version == version, result.remote == "unverified",
            result.ok == response.success
        else { throw LocalIssue.incompatible }
        guard response.success else { throw LocalIssue(rawValue: result.reason ?? "") ?? .portable }
        guard !result.written, !result.paired,
            let outer = result.outerCa, let origin = result.originCa
        else { throw LocalIssue.incompatible }
        return LinkRequirements(outer: outer, origin: origin)
    }
}

extension FileHandle {
    func prepareForChild() throws {
        // A terminated child must result in a local write error, not SIGPIPE.
        guard fcntl(fileDescriptor, F_SETNOSIGPIPE, 1) != -1 else { throw LocalIssue.unavailable }
    }
}

extension Process {
    // Only for our own helper after a deadline or cancelled offline command.
    // A suspended process cannot act on SIGTERM or read a closed input pipe.
    func stopUnresponsiveHelper() {
        guard isRunning else { return }
        let pid = processIdentifier
        if pid > 1 { Darwin.kill(pid, SIGKILL) }
    }
}
