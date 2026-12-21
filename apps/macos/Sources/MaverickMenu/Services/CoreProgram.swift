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

    func practice() async throws {
        let record = try await doctor([], in: FileManager.default.temporaryDirectory)
        try record.validate(version, kind: "loopback")
    }

    func preview(_ file: URL, stage: URL? = nil) async throws -> Preview {
        var options = ["--private-preview", "-c", file.lastPathComponent]
        if let stage { options += ["--stage", stage.path] }
        let record = try await doctor(options, in: file.deletingLastPathComponent())
        return try Preview(record, version: version, staged: stage != nil)
    }

    func importLink(_ data: Data, credential: URL, issuer: URL?, origin: URL?, to destination: URL) async throws
    {
        guard data.count <= 16 * 1024 + 2,
            let link = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
            link.hasPrefix("maverick://profile/v2?")
        else { throw LocalIssue.link }
        var options = [
            "config-uri", "import", "--uri", "-", "--credential-file", credential.path,
            "--output", destination.lastPathComponent,
        ]
        if let issuer { options += ["--ca-cert", issuer.path] }
        if let origin { options += ["--origin-ca", origin.path] }
        let (success, _) = try await command(
            options, directory: destination.deletingLastPathComponent(),
            input: Data(link.utf8))
        guard success else { throw LocalIssue.portable }
    }
}

extension FileHandle {
    func prepareForChild() throws {
        // A terminated child must result in a local write error, not SIGPIPE.
        guard fcntl(fileDescriptor, F_SETNOSIGPIPE, 1) != -1 else { throw LocalIssue.unavailable }
    }
}
