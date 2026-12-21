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

    // Keep blocking pipe reads and process waits off the main actor. These
    // short commands have bounded input and a single small response.
    private func command(_ arguments: [String], directory: URL, input: Data? = nil) async throws -> (Bool, Data)
    {
        let child = try process(arguments, directory: directory)
        return try await withTaskCancellationHandler {
            let result = try await Task.detached(priority: .userInitiated) {
                let output = Pipe()
                let source = Pipe()
                child.standardOutput = output
                child.standardInput = source
                let writer = source.fileHandleForWriting
                try writer.prepareForChild()
                try child.run()
                do {
                    if let input { try writer.write(contentsOf: input) }
                    try writer.close()
                    let data = try output.fileHandleForReading.readToEnd() ?? Data()
                    child.waitUntilExit()
                    return (child.terminationStatus == 0, data)
                } catch {
                    try? writer.close()
                    if child.isRunning { child.terminate() }
                    child.waitUntilExit()
                    throw LocalIssue.unavailable
                }
            }.value
            try Task.checkCancellation()
            return result
        } onCancel: {
            if child.isRunning { child.terminate() }
        }
    }

    private func doctor(_ args: [String], in directory: URL) async throws -> CheckResult {
        let (success, data) = try await command(["doctor", "--json"] + args, directory: directory)
        guard let record = try? JSONDecoder.maverick.decode(CheckResult.self, from: data),
            record.ok == success
        else { throw LocalIssue.incompatible }
        return record
    }

    func practiceResult() async throws -> CheckResult {
        try await doctor([], in: FileManager.default.temporaryDirectory)
    }

    func practice() async throws {
        try validatePractice(await practiceResult())
    }

    func validatePractice(_ record: CheckResult) throws {
        try record.validate(version, kind: "loopback")
        guard let checks = record.paths, PathResult.complete(checks) else { throw LocalIssue.incompatible }
    }

    func preview(_ file: URL, stage: URL? = nil, previous: URL? = nil, ports: Ports? = nil) async throws
        -> Preview
    {
        var options = ["--private-preview", "-c", "./" + file.lastPathComponent]
        if let stage { options += ["--stage", stage.path] }
        if let previous { options += ["--compare-with", previous.path] }
        if let ports {
            options += ["--socks-port", String(ports.socks)]
            if let port = ports.http { options += ["--http-port", String(port)] }
            if let port = ports.dns { options += ["--dns-port", String(port)] }
        }
        let record = try await doctor(options, in: file.deletingLastPathComponent())
        if previous != nil && record.ok && record.private?.changes == nil { throw LocalIssue.incompatible }
        return try Preview(record, version: version, staged: stage != nil)
    }

    func linkRequirements(_ data: Data) async throws -> LinkRequirements {
        try await portable(data, options: [], destination: nil)
    }

    func importLink(_ data: Data, credential: URL, issuer: URL?, origin: URL?, to destination: URL) async throws
    {
        var paths = ["--credential-file", credential.path, "--output", destination.lastPathComponent]
        if let issuer { paths += ["--ca-cert", issuer.path] }
        if let origin { paths += ["--origin-ca", origin.path] }
        _ = try await portable(data, options: paths, destination: destination)
    }

    private func portable(_ data: Data, options: [String], destination: URL?) async throws -> LinkRequirements {
        guard data.count <= 16 * 1024 + 2,
            let link = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
            link.hasPrefix("maverick://profile/v2?")
        else { throw LocalIssue.link }
        let (success, response) = try await command(
            ["config-uri", "import", "--uri", "-", "--json"] + options,
            directory: destination?.deletingLastPathComponent() ?? FileManager.default.temporaryDirectory,
            input: Data(link.utf8))
        guard let result = try? JSONDecoder.maverick.decode(PortableResult.self, from: response),
            result.interface == 1, result.version == version, result.remote == "unverified",
            result.ok == success
        else { throw LocalIssue.incompatible }
        guard success else { throw LocalIssue(rawValue: result.reason ?? "") ?? .portable }
        guard result.written == (destination != nil), result.paired == result.written,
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
