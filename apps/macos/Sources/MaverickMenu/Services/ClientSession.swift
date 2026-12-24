import Foundation

/// The only long-lived child. Its standard input is a lease on the proxy.
/// Consume replies in order, and never queue multiple observations.
@MainActor
final class ClientSession {
    private let core: CoreProgram
    private var process: Process?
    private var input: FileHandle?
    private var reader: Task<Void, Never>?
    private var poller: Task<Void, Never>?
    private var grace: Task<Void, Never>?
    private var waiting: Int?
    private var requestedAt: ContinuousClock.Instant?
    private(set) var completedRequest: ContinuousClock.Instant?
    private var failure: LocalIssue?
    private(set) var stopping = false

    #if DEBUG
        var testChildID: Int32? { process?.processIdentifier }
    #endif

    init(core: CoreProgram) { self.core = core }

    func start(
        in directory: URL, ephemeralPorts: Bool = false, document: SessionDocument? = nil,
        onStatus: @escaping @MainActor (ClientStatus) -> Void,
        onEnd: @escaping @MainActor (LocalIssue?) -> Void,
        onPendingRead: (@MainActor () -> Void)? = nil
    ) throws {
        guard process == nil, !stopping else { throw LocalIssue.manageWhileRunning }
        var arguments = ["client", "--control-stdio"]
        arguments += document == nil ? ["-c", "client.yaml"] : ["--session-config"]
        if ephemeralPorts { arguments.append("--ephemeral-ports") }
        let child = try core.process(arguments, directory: directory)
        let source = Pipe()
        let output = Pipe()
        try source.fileHandleForWriting.prepareForChild()
        child.standardInput = source
        child.standardOutput = output
        // waitUntilExit repeatedly wakes a waiting thread on macOS. Register
        // before launch and retain an early exit until stdout is fully drained.
        let (exits, completion) = AsyncStream<Bool>.makeStream()
        child.terminationHandler = { process in
            completion.yield(process.terminationReason == .exit && process.terminationStatus == 0)
            completion.finish()
        }
        try child.run()
        let writer = source.fileHandleForWriting
        if document == nil { input = writer }
        process = child
        waiting = 0
        // The startup frame may exceed pipe capacity. Keep the main actor
        // and the shutdown deadline responsive even if a child stops reading.
        let startup = document.map { document in
            Task.detached { try document.send(to: writer) }
        }
        reader = Task { [self] in
            var cleanStop = false
            do {
                if let startup {
                    try await startup.value
                    // Do not close the writer in the middle of a frame.
                    if stopping { try writer.close() } else { input = writer }
                }
                for try await line in output.fileHandleForReading.bytes.lines {
                    guard !cleanStop else { throw LocalIssue.incompatible }
                    let event = try ClientStatus.read(Data(line.utf8), version: core.version)
                    waiting = nil
                    switch event {
                    case .listening:
                        completedRequest = requestedAt
                        if !stopping { onStatus(event) }
                    case .stopped:
                        cleanStop = true
                        onStatus(event)
                    }
                }
            } catch {
                failure = error as? LocalIssue ?? .incompatible
                try? writer.close()
                requestStop()
            }
            if !cleanStop && !stopping { requestStop() }
            var exit = exits.makeAsyncIterator()
            let success = await exit.next() == true
            poller?.cancel()
            grace?.cancel()
            try? input?.close()
            input = nil
            process = nil
            let expectedExit = stopping && cleanStop && success
            onEnd(failure ?? (expectedExit ? nil : .interrupted))
        }
        poller = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(1)) } catch { return }
                guard let self, !stopping else { return }
                if let elapsed = waiting {
                    onPendingRead?()
                    if elapsed >= 10 {
                        failure = .timeout
                        requestStop()
                        return
                    }
                    waiting = elapsed + 1
                } else {
                    refresh()
                }
            }
        }
    }

    func refresh() {
        guard !stopping, let input, waiting == nil else { return }
        do {
            requestedAt = .now
            try input.write(contentsOf: Data([10]))
            waiting = 0
        } catch {
            failure = .interrupted
            requestStop()
        }
    }

    func requestStop() {
        guard !stopping, let child = process else { return }
        stopping = true
        poller?.cancel()
        try? input?.close()
        input = nil
        grace = Task {
            do { try await Task.sleep(for: .seconds(5)) } catch { return }
            guard child.isRunning else { return }
            child.terminate()
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            child.stopUnresponsiveHelper()
        }
    }

    func stop() async {
        requestStop()
        await reader?.value
    }
}
