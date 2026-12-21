import Foundation
import Observation

@Observable @MainActor
final class ClientModel {
    enum Phase: String {
        case stopped = "Stopped"
        case starting = "Starting"
        case running = "Listening"
        case stopping = "Stopping"
    }

    let library: ProfileLibrary
    private(set) var catalog = Catalog()
    private(set) var phase = Phase.stopped
    private(set) var preview: Preview?
    private(set) var candidate: Candidate?
    private(set) var listeners: Listeners?
    private(set) var report: Report?
    private(set) var sample: Date?
    // Keep the latest observation for manual export. Publish to SwiftUI
    // only when a counter, event or the session state changes.
    @ObservationIgnored private(set) var latest: (report: Report, time: Date)?
    private(set) var busy = false
    private(set) var finalSample = false
    private(set) var libraryReady = false
    var issue: LocalIssue?
    var notice: String?
    var importing = false
    @ObservationIgnored private var issueBeforeImport: LocalIssue?
    @ObservationIgnored private var session: ClientSession?
    @ObservationIgnored private var operation: Task<Void, Never>?
    @ObservationIgnored private var quitting = false

    init(library: ProfileLibrary) {
        self.library = library
        do {
            catalog = try library.load()
            libraryReady = true
        } catch { issue = .library }
    }

    var canManage: Bool { phase == .stopped && !busy && libraryReady }
    var canStart: Bool { canManage && catalog.selected != nil && candidate == nil && !importing }
    var canStop: Bool { phase == .running || (phase == .starting && session != nil) }
    var canQuitNow: Bool { !busy && session == nil && candidate == nil }

    func reviewCurrent() {
        guard canManage, let selected = catalog.selected else { return }
        perform {
            self.preview = try await self.library.core.preview(self.library.client(for: selected))
        }
    }

    func practice() {
        guard !busy && phase == .stopped else { return }
        perform {
            try await self.library.core.practice()
            self.notice = "Local practice passed. Temporary services closed. No remote server was tested."
        }
    }

    func beginImport() {
        guard canManage, !importing else { return }
        issueBeforeImport = issue
        issue = nil
        notice = nil
        importing = true
    }

    func endImport() {
        discard()
        issue = issueBeforeImport
        issueBeforeImport = nil
        importing = false
    }

    func prepare(_ source: ImportSource) {
        guard canManage else { return }
        discard()
        perform {
            self.candidate = try await self.library.prepare(source, comparing: self.catalog.profiles)
        }
    }

    func discard() {
        if let candidate { library.discard(candidate) }
        candidate = nil
    }

    func save(name: String) -> Bool {
        guard canManage, let candidate else { return false }
        do {
            catalog = try library.save(candidate, name: name, in: catalog)
            preview = candidate.preview
            self.candidate = nil
            issueBeforeImport = nil
            clearSession()
            notice = "Saved privately on this Mac. Start when you’re ready."
            return true
        } catch {
            issue = error as? LocalIssue ?? .save
            return false
        }
    }

    func select(_ profile: Profile?) {
        guard canManage, candidate == nil, profile?.id != catalog.selectedID else { return }
        perform {
            var next = self.catalog
            try next.select(profile?.id)
            let newPreview: Preview?
            if let profile {
                newPreview = try await self.library.core.preview(self.library.client(for: profile))
            } else {
                newPreview = nil
            }
            try self.library.persist(next)
            self.catalog = next
            self.preview = newPreview
            self.clearSession()
        }
    }

    func start() { start(ephemeralPorts: false) }

    func retryWithFreePorts() {
        guard issue == .addressInUse else { return }
        start(ephemeralPorts: true)
    }

    private func start(ephemeralPorts: Bool) {
        guard canStart, let selected = catalog.selected else { return }
        clearSession()
        phase = .starting
        perform {
            do {
                let file = self.library.client(for: selected)
                self.preview = try await self.library.core.preview(file)
                try Task.checkCancellation()
                try self.launch(file, ephemeralPorts: ephemeralPorts)
            } catch {
                self.phase = .stopped
                throw error
            }
        }
    }

    private func launch(_ file: URL, ephemeralPorts: Bool) throws {
        let child = ClientSession(core: self.library.core)
        try child.start(in: file.deletingLastPathComponent(), ephemeralPorts: ephemeralPorts) {
            [weak self] event in
            guard let self else { return }
            switch event {
            case .listening(let addresses, let observation):
                latest = (observation, .now)
                if listeners == addresses, let report, observation.sameActivity(as: report) { return }
                if ephemeralPorts && listeners == nil {
                    notice =
                        "Using temporary ports. Enter the addresses below in your app. Your saved settings are unchanged."
                }
                listeners = addresses
                report = observation
                phase = .running
            case .stopped(let observation):
                latest = (observation, .now)
                finalSample = true
                listeners = nil
                report = observation
                phase = .stopping
            }
            sample = latest?.time
        } onEnd: { [weak self] problem in
            guard let self else { return }
            listeners = nil
            phase = .stopped
            session = nil
            if let problem { issue = problem }
        }
        self.session = child
    }

    func stop() {
        guard let session else { return }
        phase = .stopping
        notice = nil
        listeners = nil
        session.requestStop()
    }

    func shutdown() async {
        quitting = true
        operation?.cancel()
        await operation?.value
        discard()
        stop()
        await session?.stop()
    }

    func export(to file: URL) throws {
        guard let report = latest?.report else { throw LocalIssue.report }
        let data = try report.summary(version: library.core.version, final: finalSample)
        do { try writePrivate(data, to: file) } catch { throw LocalIssue.report }
        notice = "Saved a summary without names, addresses or credentials."
    }

    private func clearSession() {
        listeners = nil
        report = nil
        finalSample = false
        sample = nil
        latest = nil
        issue = nil
        notice = nil
    }

    private func perform(_ action: @escaping @MainActor () async throws -> Void) {
        guard !busy && !quitting else { return }
        busy = true
        notice = nil
        issue = nil
        operation = Task {
            defer {
                busy = false
                operation = nil
            }
            do { try await action() } catch is CancellationError {} catch {
                issue = error as? LocalIssue ?? .unavailable
            }
        }
    }
}
