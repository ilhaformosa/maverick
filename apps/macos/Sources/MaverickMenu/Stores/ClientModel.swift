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
    private(set) var candidate: Candidate? {
        didSet { oncePortConflict = false }
    }
    // Dismissing the warning should not change the proposed retry.
    private(set) var oncePortConflict = false
    private(set) var listeners: Listeners? {
        didSet {
            if listeners != oldValue {
                addressCopy = nil
                trafficCheck = TrafficCheckWindow()
            }
            if listeners?.http == nil && guideEntry == .http { guideEntry = .socks }
        }
    }
    private(set) var report: Report? {
        didSet {
            if reportFromEarlierSession { reportFromEarlierSession = false }
            // Commands and toolbars only need to update when a report appears or clears.
            if hasReport != (report != nil) { hasReport = report != nil }
        }
    }
    private(set) var hasReport = false
    private(set) var reportFromEarlierSession = false
    private(set) var sample: Date?
    private(set) var menuLines: [String] = []
    private(set) var statusOverdue = false
    var statusTitle: String {
        phase == .running && statusOverdue ? "Status unavailable" : phase.rawValue
    }
    // Keep the latest observation for manual export. Publish to SwiftUI
    // only when a counter, event or the session state changes.
    @ObservationIgnored private(set) var latest: (report: Report, time: Date)?
    private(set) var busy = false
    private(set) var finalSample = false
    private var indexIssue: LocalIssue? = .library
    var libraryReady: Bool { indexIssue == nil }
    private(set) var libraryAccessFailed = false
    var libraryWarning: LocalIssue? { libraryAccessFailed ? .library : indexIssue }
    private var unsavedStarts: Set<UUID> = []
    var startSaveFailed: Bool {
        guard !usingOnce, let id = catalog.selectedID else { return false }
        return unsavedStarts.contains(id)
    }
    private(set) var recovery: [RecoveryCopy] = []
    private var recoveryReview: RecoveryReview?
    var recoveryPreview: Preview? { recoveryReview?.candidate.preview }
    var recoveryItem: RecoveryCopy? { recoveryReview?.copy }
    private(set) var practiceChecks: [PathResult] = []
    private(set) var temporary = false
    // Offline checks can replace the message without resolving a saved profile's bind failure.
    private var savedPortConflict = false
    // The next start can still need the last review after a busy port,
    // a cancelled run or a scheduled change that invalidated the reply.
    private enum StartReview {
        case checked(SessionDocument.Trial, beforeReset: Profile? = nil)
        case changed
    }
    private var startReview: StartReview?
    @ObservationIgnored private var interruptedReview: (selection: UUID, review: StartReview)?
    var needsStartReview: Bool {
        if case .changed = startReview { return true }
        return false
    }
    private var once: (workspace: ReviewWorkspace, saved: Preview?, previousStart: Profile?)?
    @ObservationIgnored private var runWorkspace: ReviewWorkspace?
    var usingOnce: Bool { once != nil }
    private(set) var portChanges: [String] = []
    var changedPorts: Bool { !portChanges.isEmpty }
    private(set) var updating: Profile?
    private(set) var portRevision = false
    @ObservationIgnored private var refreshPending = false
    // One write attempt during a run and a final opportunity at shutdown.
    // A different revision or a temporary session cannot clear this warning.
    private var replyWriteFailures: [UUID: UUID] = [:]
    @ObservationIgnored private var runID = UUID()
    private var runRevision: UUID?
    private(set) var libraryNeedsReload = false
    private(set) var savedMaterialChanged = false
    private(set) var credentialChanged = false
    @ObservationIgnored private var activationTask: Task<Void, Never>?
    private var trial: SessionDocument.Trial? {
        didSet {
            activationTask?.cancel()
            activationTask = nil
            // A finished trial can remain visible without any status polls.
            guard let activation = trial?.activation, activation > .now else { return }
            activationTask = Task { [weak self] in
                try? await Task.sleep(for: .seconds(activation.timeIntervalSinceNow))
                guard !Task.isCancelled else { return }
                self?.checkCredentialSchedule(at: .now)
            }
        }
    }

    var onceSwitchDue: Bool { usingOnce && phase == .running && credentialChanged }

    func checkCredentialSchedule(at date: Date) {
        if usingOnce {
            // Status ticks continue while a read is pending. Remember the
            // switch for this run even if the listener report is overdue.
            if !credentialChanged, preview?.identity.credentialSchedule?.switchedSinceReview(at: date) == true {
                credentialChanged = true
            }
            return
        }
        guard let trial, !trial.credentialIsCurrent(at: date) else { return }
        credentialChanged = true
        self.trial = nil
    }

    var replySaveFailed: Bool {
        guard !usingOnce, let id = catalog.selectedID else { return false }
        return replyWriteFailures[id] != nil
    }

    var canPrefer: Bool { !busy && eligibleReply }

    var preferenceCaution: String? {
        guard canPrefer else { return nil }
        return summary(at: .now)?.preferenceCaution
    }

    // Dismissing the message cannot restore a discarded trial. Only show
    // this guidance for a run whose reply would otherwise qualify.
    var requiresNewTrial: Bool {
        !busy && trial == nil && catalog.selected?.preferred != true && hasQualifyingReply
    }

    private var eligibleReply: Bool {
        !libraryNeedsReload && trial?.credentialIsCurrent(at: .now) == true && hasQualifyingReply
    }

    private var hasQualifyingReply: Bool {
        guard !usingOnce, !reportFromEarlierSession, preview != nil, let id = catalog.selectedID, id == runRevision,
            !replySaveFailed, let summary = summary(at: .now), summary.supportsPreference
        else { return false }
        switch phase {
        case .running: return !statusOverdue && !summary.stale
        case .stopped: return finalSample
        default: return false
        }
    }
    @ObservationIgnored private var firstSaveAttempted = false
    @ObservationIgnored private var savedReplySequence: UInt64?
    // Keep one check for the current listener set, even when the guide
    // changes type. Stop and replacement discard it, including Use Once.
    var trafficCheck = TrafficCheckWindow()
    var guide = false {
        didSet { if !guide { trafficCheck.end(.guideClosed) } }
    }
    var guideEntry = ActivityCheck.Entry.socks {
        didSet { if guideEntry != oldValue { addressCopy = nil } }
    }
    var showChecks = false
    var showLibrary = false
    var showActivity = false
    var showVersions = false
    private var failedSelection: String?
    var issue: LocalIssue? {
        didSet {
            failedSelection = nil
            if issue == .libraryChanged || issue == .missingIndex {
                libraryNeedsReload = true
                trial = nil
            }
            // A new failure supersedes older confirmations, never the reverse.
            if issue != nil { notice = nil }
        }
    }
    // A menu command can replace a copy while the guide is open.
    // Keep both views on the same confirmation, separate from other notices.
    var addressCopy: (value: String, field: String?)?
    private var otherNotice: String?
    var notice: String? {
        get {
            guard let addressCopy else { return otherNotice }
            return availableListeners == nil ? nil : "Copied \(addressCopy.value) to the clipboard."
        }
        set {
            addressCopy = nil
            otherNotice = newValue
        }
    }
    var guideCopy: String? { availableListeners == nil ? nil : addressCopy?.field }
    private var onceFailure: LocalIssue?
    var message: String? {
        guard let issue else { return notice }
        var reason = issue.help
        if let failedSelection {
            let retained = catalog.selected.map { "“\($0.shortName)” remains selected." } ?? "No profile is selected."
            reason = "Could not select “\(failedSelection)”. \(retained) The proxy is stopped.\n" + reason
        }
        if issue == .onceFailed, let onceFailure { reason += " " + onceFailure.help }
        if let notice { reason += "\n" + notice }
        return reason
    }
    var importing = false
    private(set) var reviewProgress: String?
    @ObservationIgnored private var pendingStart: Candidate?
    @ObservationIgnored private var issueBeforeImport: LocalIssue?
    @ObservationIgnored private var session: ClientSession?
    @ObservationIgnored private var operation: Task<Void, Never>?
    @ObservationIgnored private var quitting = false

    init(library: ProfileLibrary) {
        self.library = library
        discover()
    }

    var canImport: Bool { phase == .stopped && !busy }
    var canOpenProfileSheet: Bool { canImport && !importing && !showLibrary && !showChecks && !guide }
    var canManage: Bool { canImport && libraryReady && !libraryNeedsReload }
    var canChangePorts: Bool { canManage && !needsStartReview }
    var canStart: Bool {
        canManage && !needsStartReview && catalog.selected != nil && candidate == nil && !importing && !showLibrary
            && !showChecks
    }
    var canShowActivity: Bool { hasReport && !importing && !showLibrary && !showChecks }
    var canExportSummary: Bool { canShowActivity && !guide }
    var canRetryWithFreePorts: Bool { savedPortConflict && canStart }
    var canStop: Bool { phase == .running || phase == .starting }
    var canQuitNow: Bool { !busy && session == nil && candidate == nil && recoveryReview == nil }

    // A successful offline check can describe a different profile at the
    // same path. Keep the old report as history, never as proof for it.
    private func reviewTrial(_ selected: Profile, explicit: Bool) async throws -> Preview {
        do {
            let review = try await library.prepareRun(selected, showPins: explicit)
            defer { library.discard(review) }
            try Task.checkCancellation()
            // The first ports preview stays visible after cancellation.
            // Bind it too, without replacing an existing check or warning.
            if explicit || startReview == nil {
                startReview = .checked(try SessionDocument.Trial(review))
            }
            if let trial, try !trial.matches(review) {
                if !explicit { startReview = .changed }
                savedMaterialChanged = true
                self.trial = nil
                notice = "The saved profile changed. This revision needs a new reply."
            }
            checkCredentialSchedule(at: .now)
            return review.preview
        } catch {
            guard trial != nil else { throw error }
            savedMaterialChanged = true
            self.trial = nil
            if phase == .stopped { preview = nil }
            throw error
        }
    }

    func reviewCurrent(announce: Bool = true) {
        guard canManage, let selected = catalog.selected else { return }
        preview = nil
        perform {
            do {
                let checked = try await self.reviewTrial(selected, explicit: announce)
                try Task.checkCancellation()
                self.preview = checked
            } catch {
                // Change Ports can open before this launch's first preview.
                // Keep the warning about the saved copy after the sheet closes.
                if self.importing, self.updating?.id == selected.id, !Task.isCancelled {
                    self.issueBeforeImport = .comparison
                }
                throw error
            }
            if self.importing, self.updating?.id == selected.id, self.issueBeforeImport == .comparison {
                self.issueBeforeImport = nil
            }
            if announce && self.notice == nil {
                self.notice = "Profile checked offline. The server has not been contacted."
            }
        }
    }

    func practice() {
        guard !busy && phase == .stopped && !importing && !showLibrary else { return }
        perform {
            self.practiceChecks = []
            self.showChecks = true
            let record = try await self.library.core.practiceResult()
            self.practiceChecks = record.paths ?? []
            try self.library.core.validatePractice(record)
            self.notice = "Local paths passed. Temporary services closed. Your server was not contacted."
        }
    }

    func beginImport(updating original: Profile? = nil, ports: Bool = false) {
        guard canOpenProfileSheet, !ports || canChangePorts,
            original == nil || (libraryReady && !needsStartReview && original?.id == catalog.selectedID)
        else { return }
        updating = original
        portRevision = ports
        // A failed switch belongs to the attempted profile, never to the
        // copy still selected behind a separate import.
        issueBeforeImport = failedSelection == nil ? issue : nil
        issue = nil
        notice = nil
        importing = true
        if ports, preview == nil { reviewCurrent(announce: false) }
    }

    func cancelImport() async {
        guard importing else { return }
        operation?.cancel()
        await operation?.value
        if usingOnce {
            pendingStart = nil
            stop()
            await session?.stop()
        }
        discard()
    }

    func endImport() {
        pendingStart = nil
        discard()
        if !usingOnce { issue = issueBeforeImport }
        issueBeforeImport = nil
        importing = false
        updating = nil
        portRevision = false
        if libraryReady && phase == .stopped { discover() }
    }

    func checkLink(file: URL?, text: String, ready: @escaping (Data, LinkRequirements) -> Void) {
        guard importing, !busy, !usingOnce, file != nil || !text.isEmpty else { return }
        perform {
            self.reviewProgress = "Checking the portable link…"
            defer { self.reviewProgress = nil }
            try Task.checkCancellation()
            let data: Data
            if let file { data = try await PortableInput.read(file) } else { data = Data(text.utf8) }
            try Task.checkCancellation()
            let needed = try await self.library.core.linkRequirements(data)
            try Task.checkCancellation()
            if self.importing { ready(data, needed) }
        }
    }

    func prepare(_ source: ImportSource) {
        guard canImport, libraryReady || updating == nil else { return }
        discard()
        // Never stage an emergency review inside a damaged library.
        let review = libraryReady
            ? library
            : ProfileLibrary(root: FileManager.default.temporaryDirectory, core: library.core)
        perform {
            defer { self.reviewProgress = nil }
            let candidate: Candidate
            do {
                candidate = try await review.prepare(
                    source, updating: self.updating, matchesReview: self.matchesStartReview
                ) {
                    self.reviewProgress = $0
                }
            } catch let failure as LocalIssue
                where self.updating != nil && (failure == .comparison || failure == .reviewChanged)
            {
                // The installed revision failed its own check. Cancelling
                // the proposal cannot make an earlier reply current again.
                if failure == .reviewChanged { self.startReview = .changed }
                self.preview = nil
                self.savedMaterialChanged = true
                self.trial = nil
                self.issueBeforeImport = failure
                throw failure
            }
            if candidate.previous != nil && self.issueBeforeImport == .comparison {
                self.issueBeforeImport = nil
            }
            if Task.isCancelled {
                self.library.discard(candidate)
                return
            }
            self.candidate = candidate
        }
    }

    func discard() {
        if let candidate { library.discard(candidate) }
        candidate = nil
    }

    // Each offline review produces a fresh ID for an immutable document
    // and its comparison. Retrying that review on free ports keeps its ID.
    func save(name: String, confirmedID: UUID? = nil) -> Bool {
        guard canManage, let candidate else { return false }
        do {
            if candidate.updating != nil && confirmedID != candidate.id { throw LocalIssue.confirmation }
            let checked = try SessionDocument.Trial(candidate)
            catalog = try library.save(candidate, name: name, in: catalog)
            preview = candidate.preview
            self.candidate = nil
            issueBeforeImport = nil
            clearSession()
            startReview = .checked(checked)
            notice =
                candidate.updating == nil
                ? "Saved privately on this Mac. Start when you’re ready."
                : "Trial selected for the next start. The previous files are unchanged."
            return true
        } catch {
            issue = error as? LocalIssue ?? .save
            if issue == .save { scanCopies() }
            return false
        }
    }

    func savePorts(confirmedID: UUID?) -> Bool {
        guard canChangePorts, let candidate, let ports = candidate.localPorts,
            let selected = catalog.selected, candidate.updating?.id == selected.id
        else { return false }
        guard confirmedID == candidate.id else {
            issue = .confirmation
            return false
        }
        do {
            let checked = try SessionDocument.Trial(candidate)
            var next = catalog
            try next.change(selected.id) { $0.localPorts = ports }
            try library.persist(next, replacing: catalog)
            catalog = next
            preview = candidate.preview
            issueBeforeImport = nil
            discard()
            clearSession()
            startReview = .checked(checked)
            notice = "Ports saved for this revision. No credential was copied."
            return true
        } catch {
            issue = error as? LocalIssue ?? .save
            return false
        }
    }

    func resetPorts() {
        guard canManage, !importing, let item = catalog.selected, item.localPorts != nil else { return }
        edit { try $0.change(item.id) { $0.localPorts = nil } }
        if catalog.selected?.localPorts == nil {
            // The user accepted the original ports, without accepting
            // any other change to the saved profile.
            if case .checked(let binding, _) = startReview {
                startReview = .checked(binding, beforeReset: item)
            }
            clearSession(keepingSavedReview: true)
            savedPortConflict = false
            preview = nil
            notice = "Original ports restored. Check the addresses after starting."
        }
    }

    func useOnce(confirmedID: UUID? = nil, freePorts: Bool = false) -> Bool {
        guard canImport, let candidate else { return false }
        if candidate.updating != nil && confirmedID != candidate.id {
            issue = .confirmation
            return false
        }
        clearSession(keepingSavedReview: true)
        phase = .starting
        do {
            try launch(
                in: candidate.checked, ephemeralPorts: freePorts, document: candidate.document)
        } catch {
            phase = .stopped
            issue = error as? LocalIssue ?? .session
            return false
        }
        once = (candidate.workspace, preview, candidate.updating.flatMap(catalog.lastStart(in:)))
        preview = candidate.preview
        // The still-visible sheet may retry a bind error without reimporting.
        // Release its reference on readiness, dismissal or any other exit.
        pendingStart = importing ? candidate : nil
        self.candidate = nil
        return true
    }

    private func finishOnce(_ problem: LocalIssue?) {
        guard let once else { return }
        preview = once.saved
        self.once = nil
        clearSession(keepingSavedReview: true)
        defer { pendingStart = nil }
        if problem == .addressInUse, importing, !quitting, let pendingStart {
            candidate = pendingStart
            oncePortConflict = true
            issue = .addressInUse
            return
        }
        once.workspace.discard()
        if let problem {
            onceFailure = problem
            issue = problem == .addressInUse ? .onceBusy : .onceFailed
            // The review sheet can remain open after an early exit. On
            // dismissal, keep a saved warning or this failed session, never
            // an error from a later, discarded link.
            if importing && issueBeforeImport == nil { issueBeforeImport = issue }
        } else {
            notice = "Session ended. No profile saved. Restore your app’s settings."
        }
    }

    func select(_ profile: Profile?, confirmed: Bool = false, matching reviewID: UUID? = nil) {
        guard canManage, profile?.id != catalog.selectedID else { return }
        guard candidate?.id == reviewID, reviewID == nil || (importing && confirmed && profile != nil) else {
            if reviewID != nil { issue = .confirmation }
            return
        }
        if let profile, catalog.needsReview(profile), !confirmed {
            issue = .confirmation
            return
        }
        perform {
            do {
                var next = self.catalog
                try next.select(profile?.id)
                var checked: (preview: Preview, binding: SessionDocument.Trial)?
                if let selected = next.selected, confirmed {
                    checked = try await self.library.checkSelection(selected, matching: self.candidate)
                    try Task.checkCancellation()
                    guard self.candidate?.id == reviewID else { throw LocalIssue.confirmation }
                }
                try self.library.persist(next, replacing: self.catalog)
                self.catalog = next
                self.preview = checked?.preview
                self.clearSession()
                if let checked { self.startReview = .checked(checked.binding) }
                if reviewID != nil {
                    self.discard()
                    self.issueBeforeImport = nil
                    self.importing = false
                }
                self.showLibrary = false
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                self.issue = error as? LocalIssue ?? .save
                self.failedSelection = profile?.shortName
            }
        }
    }

    func keepUpdate() { keepUpdate(confirming: preferenceCaution) }

    func keepUpdate(confirming caution: String?) {
        guard !busy, !usingOnce, phase == .running || phase == .stopped,
            let selected = catalog.selected, selected.preferred != true
        else { return }
        checkCredentialSchedule(at: .now)
        guard eligibleReply else {
            if issue == nil { issue = .confirmation }
            return
        }
        let confirmingPhase = phase
        let confirmingRun = runID
        perform {
            // A fresh-looking reply may predate a failure the helper already knows about.
            // Only a running trial needs a poll issued after the user's confirmation.
            if confirmingPhase == .running {
                guard await self.readingForCheck() != nil else {
                    if self.issue == nil {
                        self.notice = "Could not confirm this run’s status. Check Activity before trying again."
                    }
                    return
                }
            }
            try Task.checkCancellation()
            let checked = try await self.reviewTrial(selected, explicit: false)
            try Task.checkCancellation()
            if self.phase == .stopped && self.savedMaterialChanged { self.preview = checked }
            self.checkCredentialSchedule(at: .now)
            guard self.phase == confirmingPhase, self.runID == confirmingRun,
                self.catalog.selectedID == selected.id, self.eligibleReply
            else {
                if self.notice == nil && self.issue == nil { self.issue = .confirmation }
                return
            }
            if let current = self.summary(at: .now)?.preferenceCaution, current != caution {
                self.notice = "The latest request changed. Check the updated result before confirming again."
                return
            }
            var next = self.catalog
            try next.prefer(selected, verifiedRevision: self.runRevision)
            try self.library.persist(next, replacing: self.catalog)
            self.catalog = next
            self.notice = "Preferred revision updated. Earlier files remain available."
        }
    }

    var portNotice: String? {
        guard listeners != nil else { return nil }
        if temporary { return "Temporary ports for this start only" }
        if changedPorts { return "Check the local addresses and update your app’s proxy settings if needed." }
        if let preview, Ports(preview.identity.listeners).automatic {
            return "Automatic ports can change on restart"
        }
        return nil
    }

    func toggleProxy() {
        if canStop { stop() } else { start() }
    }

    func start() { start(ephemeralPorts: false) }

    func retryWithFreePorts() {
        guard canRetryWithFreePorts else { return }
        start(ephemeralPorts: true)
    }

    private func start(ephemeralPorts: Bool) {
        guard canStart, let selected = catalog.selected else { return }
        // Keep the previous reading available for diagnosis if this start
        // never produces one. Eligibility always starts over.
        clearSession(keepingSavedReview: true, keepingReport: runRevision == selected.id)
        savedPortConflict = false
        runRevision = selected.id
        preview = nil
        phase = .starting
        perform {
            do {
                // A restored selection requires a new user decision. Never
                // launch the cached profile or silently substitute another.
                let current: Catalog
                do {
                    current = try self.library.load()
                } catch {
                    throw error as? LocalIssue ?? .library
                }
                guard current == self.catalog else { throw LocalIssue.libraryChanged }
                let review = try await self.library.prepareRun(selected)
                self.runWorkspace = review.workspace
                try Task.checkCancellation()
                let matches = try await self.matchesStartReview(review)
                try Task.checkCancellation()
                guard matches else {
                    self.startReview = .changed
                    self.savedMaterialChanged = true
                    throw LocalIssue.reviewChanged
                }
                self.preview = review.preview
                let checked = try SessionDocument.Trial(review)
                self.startReview = .checked(checked)
                self.trial = checked
                try self.launch(in: review.checked, ephemeralPorts: ephemeralPorts, document: review.document)
            } catch {
                self.trial = nil
                self.finishRunReview()
                self.phase = .stopped
                throw error
            }
        }
    }

    private func matchesStartReview(_ review: Candidate) async throws -> Bool {
        guard case .checked(let previous, let beforeReset) = startReview else { return !needsStartReview }
        if try previous.matches(review) { return true }
        // Use Original Ports can intentionally change the document. Check
        // the same saved profile with its earlier overrides for comparison
        // only. The actual launch always uses the new review.
        guard let beforeReset, review.localPorts == nil else { return false }
        let comparison = try await library.prepareRun(beforeReset)
        defer { library.discard(comparison) }
        return try previous.matches(comparison)
    }

    private func finishRunReview() {
        runWorkspace?.discard()
        runWorkspace = nil
    }

    private func launch(in directory: URL, ephemeralPorts: Bool, document: SessionDocument? = nil) throws {
        let child = ClientSession(core: library.core)
        try child.start(in: directory, ephemeralPorts: ephemeralPorts, document: document) {
            [weak self] event in
            guard let self else { return }
            defer { updateMenu(at: .now) }
            switch event {
            case .listening(let addresses, let observation):
                if finalSample { finalSample = false }
                pendingStart = nil
                latest = (observation, .now)
                if !refreshPending, listeners == addresses, let report, observation.sameActivity(as: report) {
                    return
                }
                refreshPending = false
                if listeners == nil {
                    temporary = ephemeralPorts
                    let configured = ephemeralPorts
                        ? Ports(socks: 0, http: addresses.http.map { _ in 0 }, dns: addresses.dns.map { _ in 0 })
                        : Ports(preview?.identity.listeners ?? addresses)
                    if let once {
                        portChanges = addresses.changes(since: once.previousStart, configured: configured)
                    } else if let selected = catalog.selected {
                        portChanges = addresses.changes(since: catalog.lastStart(in: selected), configured: configured)
                        rememberStart(selected, addresses: addresses, configured: configured)
                    }
                    if ephemeralPorts {
                        notice = "Using temporary ports. Your saved settings are unchanged."
                    }
                }
                rememberReply(observation, final: false)
                listeners = addresses
                report = observation
                phase = .running
            case .stopped(let observation):
                latest = (observation, .now)
                rememberReply(observation, final: true)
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
            guide = false
            if problem != nil || !finalSample || report?.latestReply == nil { trial = nil }
            session = nil
            // A running profile describes the original launch. Never carry
            // that identity over to the next start after a detected change.
            if savedMaterialChanged && !usingOnce { preview = nil }
            finishRunReview()
            updateMenu(at: .now)
            if usingOnce {
                finishOnce(problem)
            } else if let problem {
                savedPortConflict = problem == .addressInUse
                issue = problem
            }
        } onPendingRead: { [weak self] in
            self?.updateMenu(at: .now)
        }
        self.session = child
    }

    // Use the existing status poll, including ticks while a read is pending.
    // An unchanged read clears an overdue warning without aging the report.
    func updateMenu(at now: Date) {
        checkCredentialSchedule(at: now)
        let current = phase == .running ? summary(at: now) : nil
        let overdue = current?.stale ?? false
        let lines = current?.menuLines ?? []
        if statusOverdue != overdue {
            statusOverdue = overdue
            if overdue {
                addressCopy = nil
                trafficCheck.end(.status)
            }
        }
        if menuLines != lines { menuLines = lines }
    }

    func summary(at now: Date) -> SessionSummary? {
        guard let report, let sample, let read = latest?.time else { return nil }
        return SessionSummary(report: report, sample: sample, read: read, now: now)
    }

    /// A stale address is useful as history, but unsafe to offer as current setup.
    var availableListeners: Listeners? {
        guard phase == .running, !statusOverdue, let read = latest?.time,
            !SessionSummary.stale(read: read, at: .now)
        else { return nil }
        return listeners
    }

    // The first and last readings must have been requested after the boundary.
    // An earlier poll may still be in flight. Let the existing poller finish it.
    func readingForCheck() async -> Report? {
        guard availableListeners != nil, let session else { return nil }
        let start = ContinuousClock.now
        session.refresh()
        while !Task.isCancelled {
            do { try await Task.sleep(for: .milliseconds(200)) } catch { return nil }
            guard self.session === session, availableListeners != nil,
                start.duration(to: ContinuousClock.now) <= .seconds(6)
            else { return nil }
            if let issued = session.completedRequest, issued >= start { return latest?.report }
        }
        return nil
    }

    func refresh() {
        guard phase == .running else { return }
        refreshPending = true
        session?.refresh()
    }

    func cancelPractice() {
        guard showChecks, busy, phase == .stopped else { return }
        operation?.cancel()
        showChecks = false
    }

    func stop() {
        guard let session else {
            if phase == .starting { operation?.cancel() }
            return
        }
        phase = .stopping
        notice = nil
        listeners = nil
        session.requestStop()
    }

    func shutdown() async {
        quitting = true
        activationTask?.cancel()
        operation?.cancel()
        await operation?.value
        discard()
        cancelRecovery()
        stop()
        await session?.stop()
    }

    var earlierSessionWarning: String? {
        guard reportFromEarlierSession else { return nil }
        return phase == .starting
            ? "Waiting for status. Activity still shows the previous session."
            : "The latest start produced no status. Activity shows the previous session."
    }

    struct SummaryExport {
        fileprivate let data: Data
        let description: String
    }

    // Freeze the reading described by the save panel, even if a status
    // arrives while the user chooses a destination. Keep dates in the UI.
    func prepareExport() throws -> SummaryExport {
        guard let latest else { throw LocalIssue.report }
        let source: String
        if let earlierSessionWarning {
            source = earlierSessionWarning
        } else if phase == .running {
            source = statusOverdue || SessionSummary.stale(read: latest.time, at: .now)
                ? "Status is overdue. Exporting the last available reading."
                : "Current session."
        } else {
            source = finalSample ? "Final session totals." : "Last available reading. Final totals are missing."
        }
        return SummaryExport(
            data: try latest.report.summary(version: library.core.version, final: finalSample),
            description: "\(source) Read \(latest.time.formatted(date: .abbreviated, time: .standard))."
                + (usingOnce ? " This summary will remain after the one-time session ends." : ""))
    }

    func export(to file: URL, snapshot: SummaryExport? = nil) throws {
        let summary = try snapshot ?? prepareExport()
        do { try writePrivate(summary.data, to: file) } catch { throw LocalIssue.report }
        if issue == .report { issue = nil }
        notice = "Saved a summary without names, addresses or credentials."
    }

    private func clearSession(keepingSavedReview: Bool = false, keepingReport: Bool = false) {
        if !keepingSavedReview {
            savedPortConflict = false
            startReview = nil
        }
        listeners = nil
        reportFromEarlierSession = keepingReport && hasReport
        if !keepingReport {
            report = nil
            finalSample = false
            sample = nil
            latest = nil
        }
        runID = UUID()
        runRevision = nil
        trial = nil
        credentialChanged = false
        savedMaterialChanged = false
        firstSaveAttempted = false
        savedReplySequence = nil
        refreshPending = false
        guide = false
        temporary = false
        portChanges = []
        issue = nil
        notice = nil
    }

    func discover() {
        guard canImport, !importing, candidate == nil else { return }
        cancelRecovery()
        libraryNeedsReload = false
        let loaded: Catalog?
        do {
            loaded = try library.loadIfPresent()
            if issue == .libraryChanged || issue == .missingIndex || issue == .library || (!libraryReady && issue == .save) {
                issue = nil
            }
            indexIssue = nil
        } catch {
            loaded = nil
            let problem = error as? LocalIssue
            indexIssue = problem ?? .library
            libraryAccessFailed = problem != .library && problem != .missingIndex
        }
        // An unavailable index hides the selection. Keep only its
        // start check, never a reply or a runnable cached profile.
        if loaded == nil, let selection = catalog.selectedID, let startReview {
            interruptedReview = (selection, startReview)
        }
        let current = loaded ?? Catalog()
        if current != catalog {
            preview = nil
            // A rename or another edit to the list does not authorize
            // a replacement of the file behind the same selection.
            clearSession(keepingSavedReview: current.selectedID == catalog.selectedID)
            savedPortConflict = false
            catalog = current
        }
        if let loaded, let interruptedReview {
            if loaded.selectedID == interruptedReview.selection { startReview = interruptedReview.review }
            self.interruptedReview = nil
        }
        guard libraryReady || !libraryAccessFailed else {
            recovery = []
            return
        }
        scanCopies()
    }

    private func scanCopies() {
        do {
            recovery = try library.discover(in: catalog)
            libraryAccessFailed = false
            if let recoveryItem, !recovery.contains(recoveryItem) || !recoveryItem.reviewable { cancelRecovery() }
        } catch {
            recovery = []
            cancelRecovery()
            libraryAccessFailed = true
        }
    }

    func repair(fromBackup: Bool) {
        guard canImport, !libraryReady, !importing, candidate == nil else { return }
        // Access may have returned since the user opened the repair sheet.
        discover()
        guard !libraryAccessFailed else { return }
        guard !libraryReady else {
            notice = "The current index is readable again. No repair was needed."
            return
        }
        do {
            catalog = try library.repair(fromBackup: fromBackup)
            interruptedReview = nil
            indexIssue = nil
            if issue == .save { issue = nil }
            cancelRecovery()
            scanCopies()
            notice = fromBackup
                ? "Index backup restored. Previously archived copies can reappear. No profile selected. Check authorization before use."
                : "Index ready. No profile selected. Review the private files and certificates before use."
        } catch { issue = .save }
    }

    func inspect(_ item: RecoveryCopy) {
        guard canManage else { return }
        cancelRecovery()
        let previous = catalog
        perform {
            guard item.reviewable else { throw LocalIssue.missingClient }
            let draft = try await self.library.prepare(.yaml(item.file))
            self.recoveryReview = RecoveryReview(copy: item, catalog: previous, candidate: draft)
        }
    }

    func cancelRecovery() {
        if let review = recoveryReview { library.discard(review.candidate) }
        recoveryReview = nil
    }

    func register(name: String) {
        guard canManage, let review = recoveryReview else { return }
        perform {
            defer { self.scanCopies() }
            do {
                self.catalog = try await self.library.register(review, name: name, in: self.catalog)
                self.cancelRecovery()
                self.notice = "Registered privately. Choose the profile to use it."
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                let issue = error as? LocalIssue ?? .save
                if ![.save, .invalidName, .duplicateName].contains(issue) { self.cancelRecovery() }
                throw issue
            }
        }
    }

    func rename(_ item: Profile, to name: String) {
        edit {
            let valid = try $0.checkedName(name, except: item.id)
            try $0.change(item.id) { $0.name = valid }
        }
    }

    func archive(_ item: Profile, archived: Bool) {
        edit { try $0.change(item.id) { $0.archived = archived } }
    }

    func retain(_ item: Profile) {
        edit { try $0.change(item.id) { $0.retained = !item.isRetained } }
    }

    func move(_ item: Profile, by offset: Int) { edit { $0.move(item, by: offset) } }

    private func edit(_ update: (inout Catalog) throws -> Void) {
        guard canManage, !importing else { return }
        do {
            var updated = catalog
            try update(&updated)
            guard updated != catalog else { return }
            try library.persist(updated, replacing: catalog)
            if updated.selectedID != catalog.selectedID {
                preview = nil
                clearSession()
            }
            catalog = updated
            // Editing a name or bookmark cannot repair a failed connection.
            if issue == .invalidName || issue == .duplicateName || issue == .save || issue == .libraryChanged {
                issue = nil
            }
        } catch { issue = error as? LocalIssue ?? .save }
    }

    private func rememberStart(_ profile: Profile, addresses: Listeners, configured: Ports) {
        do {
            var next = catalog
            try next.change(profile.id) {
                $0.lastStarted = .now
                $0.lastPorts = Ports(addresses)
                $0.lastListeners = addresses
                $0.lastConfiguredPorts = configured
            }
            try library.persist(next, replacing: catalog)
            catalog = next
            unsavedStarts.remove(profile.id)
        } catch {
            unsavedStarts.insert(profile.id)
            if (error as? LocalIssue) == .libraryChanged { issue = .libraryChanged }
        }
    }

    func rememberReply(_ report: Report, final: Bool) {
        guard !usingOnce, let profile = catalog.selected, let event = report.latestReply,
            final ? savedReplySequence != event.sequence : !firstSaveAttempted
        else { return }
        // One live attempt and one final opportunity, even if the first
        // write failed and the most recent event has not changed.
        firstSaveAttempted = true
        let time = latest?.time ?? .now
        do {
            var next = catalog
            try next.change(profile.id) { item in
                item.lastReply = event.date(at: time)
                if let tcp = report.activity.tcpFirstReply { item.lastTCPReply = tcp.date(at: time) }
                if let udp = report.activity.udpFirstDelivery { item.lastUDPDelivery = udp.date(at: time) }
            }
            try library.persist(next, replacing: catalog)
            catalog = next
            savedReplySequence = event.sequence
            if let failed = replyWriteFailures.removeValue(forKey: profile.id), failed == runID {
                if issue == .libraryChanged { issue = nil }
                notice = "The missing reply time was saved on stop."
            }
        } catch {
            replyWriteFailures[profile.id] = runID
            if (error as? LocalIssue) == .libraryChanged { issue = .libraryChanged }
        }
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
