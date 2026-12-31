import Foundation

/// Events from overlapping flows cannot be paired with one another.
struct SessionSummary {
    struct Flow {
        let text: String
        let warning: Bool
        let detail: String?
    }
    let report: Report
    let sample: Date
    let read: Date
    let now: Date

    static func stale(read: Date, at now: Date) -> Bool {
        now.timeIntervalSince(read) > 6 || read.timeIntervalSince(now) > 1
    }

    var stale: Bool { Self.stale(read: read, at: now) }

    func age(_ event: Event) -> String {
        let seconds = Int(max(0, now.timeIntervalSince(event.date(at: sample))))
        if seconds < 5 { return "just now" }
        if seconds < 60 { return "\(seconds)s ago" }
        if seconds < 3600 { return "\(seconds / 60)m ago" }
        if seconds < 86400 { return "\(seconds / 3600)h ago" }
        return event.date(at: sample).formatted()
    }

    var transferNotice: String? {
        guard !stale, report.tcp.activeRelays > 0 else { return nil }
        return "Stopping or quitting may interrupt uploads. Check with the recipient."
    }

    // SwiftUI commands can keep their last rendered strings across opens.
    // Only publish content changes, including the expiry of earlier events.
    var menuLines: [String] {
        guard !stale else { return [] }
        var lines = ["TCP · \(tcp.text)", "UDP · \(udp.text)"]
        if let transferNotice { lines.append(transferNotice) }
        if let label = failureLabel { lines.append(label) }
        return lines
    }

    // Listening alone says nothing about whether the selected app has
    // used the proxy. Keep local checks and earlier activity distinct.
    var waitingForFirstApp: Bool {
        !stale && report.activity.lastSequence == nil && report.local.socksAccepted == 0
            && report.local.httpAccepted == 0 && report.local.dnsRequests == 0
            && report.tcp.requests == 0 && report.udp.received == 0
    }

    var latestFailure: Event? {
        let a = report.activity
        return [a.localFailed, a.tcpFailed, a.latestRelayFailure, a.udpFailed]
            .compactMap { $0 }.max { $0.sequence < $1.sequence }
    }

    // A late first reply on an older connection must not outweigh a newer
    // failed request to the same listener. Ordinals are local to each listener.
    var waitingForReplyAfterFailure: [String] {
        [ActivityCheck.Entry.socks, .http].compactMap { entry in
            guard let tcp = entry.tcp(report.local) else { return nil }
            if tcp.handshakeRecoveryPending == true { return entry.rawValue }
            // An earlier high-numbered reply and a later unrelated reply
            // cannot together establish recovery on this listener.
            if let pending = tcp.unresolvedFailureRequest {
                return pending == 0 ? nil : entry.rawValue
            }
            // Earlier cores only reported the highest numbers by outcome.
            let broken = tcp.newestInterruptedRequest ?? 0
            let unresolved = tcp.newestFailedRequest > tcp.newestRepliedRequest
                || (broken > 0 && broken >= tcp.newestRepliedRequest)
            return unresolved ? entry.rawValue : nil
        }
    }

    var supportsPreference: Bool {
        guard let reply = report.latestReply, reply.follows(latestFailure) else { return false }
        return waitingForReplyAfterFailure.isEmpty && !tcpRecoveryUnknown && !udpRecoveryUnknown
    }

    // Preference records a working revision. A different request, even on
    // the same listener, may still need confirmation in the user's app.
    var preferenceCaution: String? {
        guard supportsPreference else { return nil }
        let details = [ActivityCheck.Entry.socks, .http].compactMap { entry -> String? in
            guard let tcp = entry.tcp(report.local), tcp.requests > 0 else { return nil }
            let latest = tcp.latestResult ?? .unknown
            let text: String
            switch latest {
            case .replied: return nil
            case .requested, .admitted: text = "No reply recorded yet"
            default: text = latest.title(finished: true)
            }
            return "Latest \(entry.rawValue) TCP request · \(text)"
        }
        guard !details.isEmpty else { return nil }
        return (["A reply was recorded during this run."] + details
            + ["Check any important upload with the recipient."]).joined(separator: "\n")
    }

    // An older association can deliver its first reply after a different
    // open failed. This report has no request number for UDP delivery.
    var udpRecoveryUnknown: Bool { report.activity.udpFailed != nil || report.udp.openFailures > 0 }

    // A higher reply number alone cannot date the reply. A later global
    // event could come from an older request or from the other listener.
    var tcpRecoveryUnknown: Bool {
        let a = report.activity
        // A later admission has no listener ID here. An older core may
        // leave the session uncertain without proving either port failed.
        let admittedAfterReply = a.tcpFirstReply != nil && a.tcpAdmitted?.follows(a.tcpFirstReply) == true
        for entry in [ActivityCheck.Entry.socks, .http] {
            let tcp = entry.tcp(report.local)
            if tcp?.hasUnconfirmedAdmission(
                admittedAfterReply: admittedAfterReply, totalReplies: report.tcp.flowsWithReply
            ) == true { return true }
            // Older helpers cannot tie a new handshake to its first reply.
            // An unrelated UDP delivery or TCP admission proves nothing here.
            if entry.handshakeIssues(report.local) > 0 && tcp?.handshakeRecoveryPending == nil { return true }
        }
        if report.local.handshakeTimeouts > 0,
            report.local.httpTcp?.handshakeRecoveryPending == nil || report.local.socksTcp?.handshakeRecoveryPending == nil
        { return true }
        guard a.tcpFailed != nil || a.latestRelayFailure != nil else { return false }
        guard let socks = report.local.socksTcp, let http = report.local.httpTcp else { return true }
        if socks.unresolvedFailureRequest != nil && http.unresolvedFailureRequest != nil { return false }

        // Core 1.12 reports the highest numbers per listener. After the
        // ordinal check above, a single TCP reply has an unambiguous time.
        guard let failure = a.tcpFailed, a.latestRelayFailure == nil,
            a.tcpFirstReply?.follows(failure) == true
        else { return true }
        if report.tcp.flowsWithReply == 1 { return false }
        // With several replies, the last request can still prove recovery
        // if it began after failure and all requests used one listener.
        return a.tcpRequested?.follows(failure) != true
            || max(socks.newestRepliedRequest, http.newestRepliedRequest) != report.tcp.requests
    }

    func preferenceRecovery(running: Bool) -> String? {
        let listeners = waitingForReplyAfterFailure
        let names = listeners.joined(separator: ", ")
        if udpRecoveryUnknown {
            let start = running ? "Restart the proxy" : "Start this revision again"
            let next = listeners.isEmpty ? "check a fresh request" : "check a new TCP reply on \(names)"
            return "A UDP session failed to open. Other replies cannot confirm recovery. \(start) and \(next)."
        }
        if !listeners.isEmpty {
            return running
                ? "Open a new TCP connection on \(names) and confirm the reply in your app."
                : "Start this revision again and check for a new TCP reply on \(names)."
        }
        if tcpRecoveryUnknown {
            return "This core cannot confirm the outcome. Restart the proxy and check for a fresh reply."
        }
        return nil
    }

    var recentFailure: Event? {
        guard !stale, let failure = latestFailure,
            now.timeIntervalSince(failure.date(at: sample)) < 90
        else { return nil }
        return failure
    }

    var failureLabel: String? {
        if !stale, let entry = pendingWriteError {
            return "\(entry.rawValue) · local confirmation failed"
        }
        guard let failure = recentFailure else { return nil }
        if failure.sequence == report.activity.udpFailed?.sequence {
            return "UDP open failed · \(age(failure))"
        }
        if failure.sequence == report.activity.tcpFailed?.sequence, !waitingForReplyAfterFailure.isEmpty {
            return "TCP request failed · \(age(failure))"
        }
        if failure.sequence == report.activity.latestRelayFailure?.sequence, !waitingForReplyAfterFailure.isEmpty {
            // The last failure time can belong to a different listener.
            return "Check \(waitingForReplyAfterFailure.joined(separator: ", "))"
        }
        let earlier = report.latestReply?.follows(failure) == true
        let label: String
        if failure.sequence == report.activity.localFailed?.sequence,
            let issue = report.local.lastFailure, issue == .socks || issue == .http
        {
            label = earlier && pendingHandshake == nil ? "Earlier local handshake issue" : "Local handshake issue"
        } else {
            label = earlier ? "Earlier failure" : "Recent failure"
        }
        return "\(label) · \(age(failure))"
    }

    private var pendingWriteError: ActivityCheck.Entry? {
        [ActivityCheck.Entry.socks, .http].first { entry in
            guard let tcp = entry.tcp(report.local), let number = tcp.newestLocalWriteErrorRequest, number > 0 else {
                return false
            }
            return tcp.unresolvedFailureRequest == number
        }
    }

    // Only the latest local issue has a timestamp. Earlier warnings on
    // other listeners stay in waitingForReplyAfterFailure.
    private var pendingHandshake: LocalStats.Refusal? {
        let local = report.local
        switch local.lastFailure {
        case .http where ActivityCheck.Entry.http.needsHandshakeCheck(local): return .http
        case .socks where ActivityCheck.Entry.socks.needsHandshakeCheck(local): return .socks
        case .timeout where local.socksTcp?.handshakeRecoveryPending != false
            || local.httpTcp?.handshakeRecoveryPending != false: return .timeout
        default: return nil
        }
    }

    var currentLocalIssue: LocalStats.Refusal? {
        let a = report.activity
        guard !stale, let failed = a.localFailed, now.timeIntervalSince(failed.date(at: sample)) < 90
        else { return nil }
        if let pendingHandshake { return pendingHandshake }
        guard failed.follows(a.tcpAdmitted), failed.follows(a.udpAdmitted),
            failed.follows(report.latestReply), failed.follows(a.dnsReply)
        else { return nil }
        return report.local.lastFailure
    }

    var tcp: Flow {
        let a = report.activity
        if !stale, let entry = pendingWriteError {
            return Flow(
                text: "\(entry.rawValue) confirmation failed", warning: true,
                detail: ActivityCheck.TCP.localWriteError.guidance(finished: true))
        }
        if !stale, let failure = a.latestRelayFailure, failure.follows(a.tcpFailed),
            now.timeIntervalSince(failure.date(at: sample)) < 90,
            a.tcpFirstReply?.follows(failure) != true || !waitingForReplyAfterFailure.isEmpty
        {
            let reset = failure.sequence == a.tcpReset?.sequence
            return Flow(
                text: "\(reset ? "Transfer reset" : "Transfer interrupted") · \(age(failure))", warning: true,
                detail: "Check the result in your app. A first reply cannot confirm the entire transfer.")
        }
        if !stale, let failure = a.tcpFailed, now.timeIntervalSince(failure.date(at: sample)) < 90,
            !waitingForReplyAfterFailure.isEmpty, a.tcpFirstReply?.follows(failure) == true
        {
            return Flow(
                text: "Reply seen, another request failed", warning: true,
                detail: "Check a new connection on \(waitingForReplyAfterFailure.joined(separator: ", ")). See Activity for details.")
        }
        // Request numbers are comparable only within a single listener.
        let used = [report.local.socksTcp, report.local.httpTcp].compactMap { $0 }.filter { $0.requests > 0 }
        if !stale, used.count == 1, let latest = used[0].latestResult {
            switch latest {
            case .idle, .noReply, .cancelled, .partialReply, .admitted, .requested:
                return Flow(
                    text: latest.title(finished: false), warning: latest == .partialReply,
                    detail: latest.guidance(finished: false, stateKnown: true))
            default: break
            }
        }
        return flow(
            requested: a.tcpRequested, opened: a.tcpAdmitted, failed: a.tcpFailed,
            reply: a.tcpFirstReply, issue: report.tcp.lastFailure,
            active: report.tcp.activeRelays, received: false,
            empty: a.localAccepted == nil ? "Waiting for an app" : "No TCP open yet")
    }
    var udp: Flow {
        if !stale && report.configured.udpAllowed == .none {
            return Flow(text: "Unavailable for this profile", warning: false, detail: nil)
        }
        let a = report.activity
        return flow(
            requested: nil, opened: a.udpAdmitted, failed: a.udpFailed,
            reply: a.udpFirstDelivery, target: a.udpFirstReply, issue: report.udp.lastFailure,
            udpTotal: report.udp.deliveredToSocket, received: report.udp.received > 0, empty: "No datagrams yet")
    }

    private func flow(
        requested: Event?, opened: Event?, failed: Event?, reply: Event?,
        target: Event? = nil, issue: OpenIssue?, active: UInt64 = 0,
        udpTotal: UInt64? = nil, received: Bool, empty: String
    ) -> Flow {
        func plain(_ text: String) -> Flow { Flow(text: text, warning: false, detail: nil) }
        func sends(_ total: UInt64) -> Flow {
            plain("\(total) \(total == 1 ? "reply" : "replies") sent locally this run")
        }
        guard !stale else { return plain("Status unavailable") }
        let ongoing = active == 1 ? "1 active connection" : "\(active) active connections"
        let events = [requested, opened, failed, reply, target].compactMap { $0 }
        guard let last = events.max(by: { $0.sequence < $1.sequence }) else {
            if active > 0 { return plain(ongoing) }
            return plain(received ? "Local contact only" : empty)
        }
        guard now.timeIntervalSince(last.date(at: sample)) < 90 else {
            // A long-lived UDP association timestamps only its first local send.
            if let udpTotal { return sends(udpTotal) }
            return plain(active > 0 ? ongoing : "No recent events")
        }
        if let target, target.sequence == last.sequence {
            return Flow(
                text: "Reply at proxy · \(age(target))", warning: false,
                detail: "Local delivery is unconfirmed. Check the app and UDP details in Activity.")
        }
        if let failed, failed.follows(opened), failed.follows(requested), failed.follows(reply),
            now.timeIntervalSince(failed.date(at: sample)) < 90
        {
            let label = reply == nil ? "Open failed" : "Some requests failed"
            return Flow(text: "\(label) · \(age(failed))", warning: true, detail: issue?.help)
        }
        if let requested, requested.sequence == last.sequence {
            return plain("Request received · \(age(requested))")
        }
        if let reply, reply.sequence == last.sequence {
            if let udpTotal {
                if udpTotal > 1 { return sends(udpTotal) }
                return Flow(
                    text: "Sent locally \(age(reply))", warning: false,
                    detail: "Check your app to confirm it received the UDP reply.")
            }
            return Flow(
                text: "Reply observed \(age(reply))", warning: false,
                detail: (active > 0 ? "\(ongoing). " : "") + "Check the full result in your app.")
        }
        return plain(udpTotal == nil ? "Destination accepted · no newer reply" : "Session accepted · no newer reply")
    }
}
