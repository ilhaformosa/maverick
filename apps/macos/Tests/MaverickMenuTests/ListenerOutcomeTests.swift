import Foundation
import XCTest

@testable import MaverickMenu

final class ListenerOutcomeTests: XCTestCase {
    private typealias Fields = [String: Any]

    private func sample(
        socks: Fields = [:], http: Fields = [:], local: Fields = [:], events: [String: Int] = [:]
    ) throws -> Report {
        func listener(_ fields: Fields) -> Fields {
            var values: Fields = [
                "requests": 0, "admitted": 0, "flows_with_reply": 0, "open_failures": 0,
                "active_relays": 0, "newest_admitted_request": 0, "newest_failed_request": 0,
                "newest_replied_request": 0, "unresolved_failure_request": 0,
            ]
            values.merge(fields) { _, new in new }
            return values
        }
        let a = listener(socks)
        let b = listener(http)
        func total(_ key: String) -> Int { (a[key] as? Int ?? 0) + (b[key] as? Int ?? 0) }
        var stats: Fields = [
            "socks_tcp": a, "http_tcp": b, "socks_accepted": 0, "http_accepted": 0, "socks_invalid": 0,
            "http_invalid": 0, "handshake_timeouts": 0, "capacity": 0, "udp_invalid": 0,
            "udp_receive_errors": 0, "udp_send_errors": 0, "dns_requests": 0, "dns_replies": 0, "dns_failures": 0,
        ]
        stats.merge(local) { _, new in new }
        let delivered = events["udp_first_delivery"] == nil ? 0 : 1
        let fields: Fields = [
            "schema": 1, "version": "test", "compiled_h3": true, "local": stats,
            "configured": [
                "application_dns_path": "unverified", "tcp_preference": "h2", "intermediary": "none",
                "udp_allowed": "h2_legacy", "local_dns_relay": false, "client_shaping": false,
                "system_routing_changed": false,
            ] as Fields,
            "activity": events.mapValues { ["sequence": $0, "age_ms": 10] },
            "tcp": [
                "requests": total("requests"), "active_relays": total("active_relays"),
                "h2_admitted": total("admitted"), "h3_admitted": 0, "websocket_admitted": 0,
                "flows_with_reply": total("flows_with_reply"), "idle_timeouts": 0,
                "open_failures": total("open_failures"),
            ],
            "udp": [
                "h2_legacy_admitted": delivered, "h2_reliable_admitted": 0, "h3_native_admitted": 0,
                "received": delivered, "queued": 0, "target_replies": delivered, "delivered_to_socket": delivered,
                "open_failures": events["udp_failed"] == nil ? 0 : 1,
                "oversize": 0, "queue_full": 0, "session_limit": 0, "session_closed": 0,
                "reply_oversize": 0, "ingress_queue_full": 0, "session_queue_full": 0,
            ],
            "h3_pool": [
                "connections_created": 0, "streams_reused": 0, "single_stream_peers": 0, "idle_replacements": 0,
            ],
            "automatic_selection": ["h3_unavailable": 0, "h3_cooldown_skips": 0, "h3_udp_unsupported": 0],
        ]
        return try JSONDecoder.maverick.decode(Report.self, from: JSONSerialization.data(withJSONObject: fields))
    }

    private func summary(_ report: Report) -> SessionSummary {
        let now = Date.now
        return SessionSummary(report: report, sample: now, read: now, now: now)
    }

    func testOnlyTheNewestRequestSuppliesItsEnding() throws {
        let base = try sample()
        var current: Fields = ["requests": 1, "admitted": 1, "newest_admitted_request": 1]
        let legacy = try sample(socks: current)
        XCTAssertNil(legacy.local.socksTcp?.latestResult)
        XCTAssertNil(legacy.local.socksTcp?.newestLocalWriteErrorRequest)
        XCTAssertNil(ActivityCheck.compare(base, legacy, for: .socks)?.requestNumber)
        XCTAssertTrue(ActivityCheck.TCP.admitted.guidance(finished: false).contains("cannot confirm"))
        let cases: [(String, ActivityCheck.TCP)] = [
            ("admitted", .admitted), ("idle_timeout", .idle(replied: false)), ("graceful", .noReply),
            ("cancelled", .cancelled(replied: false)), ("reset", .interrupted), ("interrupted", .interrupted),
        ]
        for (state, expected) in cases {
            current["latest_request_state"] = state
            let report = try sample(socks: current)
            let check = try XCTUnwrap(ActivityCheck.compare(base, report, for: .socks))
            XCTAssertEqual(check.requestNumber, 1)
            XCTAssertEqual(check.tcp, expected)
            if state != "admitted" { XCTAssertFalse(check.tcp.guidance(finished: false).contains("Waiting")) }
        }
        current["flows_with_reply"] = 1
        current["newest_replied_request"] = 1
        current["latest_request_state"] = "reset"
        let partial = try sample(socks: current)
        XCTAssertEqual(ActivityCheck.compare(base, partial, for: .socks)?.tcp, .partialReply)
        current["requests"] = 2
        current["latest_request_state"] = "opening"
        let pending = try sample(socks: current, events: ["tcp_idle_timeout": 1])
        XCTAssertEqual(ActivityCheck.compare(base, pending, for: .socks)?.tcp, .requested)
        current["admitted"] = 2
        current["newest_admitted_request"] = 2
        current["latest_request_state"] = "idle_timeout"
        let idle = try sample(socks: current, events: ["tcp_idle_timeout": 2])
        XCTAssertEqual(ActivityCheck.compare(base, idle, for: .socks)?.tcp, .idle(replied: false))
        XCTAssertEqual(ActivityCheck.compare(pending, idle, for: .socks)?.tcp, .waiting)
    }

    func testPreferenceDescribesTheLatestRequestOnEachListener() throws {
        var socks: Fields = [
            "requests": 2, "admitted": 2, "newest_admitted_request": 2,
            "flows_with_reply": 1, "newest_replied_request": 1,
            "newest_local_write_error_request": 0,
        ]
        let events = ["tcp_first_reply": 1, "tcp_requested": 2, "tcp_admitted": 3]
        for (state, text) in [
            ("graceful", "Connection ended without a reply"),
            ("idle_timeout", "Idle timeout without a reply"),
            ("cancelled", "Cancelled without a reply"),
            ("admitted", "No reply recorded yet"),
        ] {
            socks["latest_request_state"] = state
            let result = summary(try sample(socks: socks, events: events))
            XCTAssertTrue(result.supportsPreference)
            let prompt = try XCTUnwrap(result.preferenceCaution)
            XCTAssertTrue(prompt.contains("Latest SOCKS5 TCP request · \(text)"))
            XCTAssertFalse(prompt.contains("HTTP CONNECT"))
            XCTAssertTrue(prompt.contains("Check any important upload with the recipient."))
        }

        socks["latest_request_state"] = "idle_timeout"
        var http = socks
        http["latest_request_state"] = "cancelled"
        let replies = ["tcp_requested": 4, "tcp_admitted": 5, "tcp_first_reply": 6]
        let both = summary(try sample(socks: socks, http: http, events: replies))
        let prompt = try XCTUnwrap(both.preferenceCaution)
        XCTAssertTrue(prompt.contains("Latest SOCKS5 TCP request · Idle timeout without a reply"))
        XCTAssertTrue(prompt.contains("Latest HTTP CONNECT TCP request · Cancelled without a reply"))

        http["flows_with_reply"] = 2
        http["newest_replied_request"] = 2
        http["latest_request_state"] = "graceful"
        let other = summary(try sample(socks: socks, http: http, events: replies))
        XCTAssertTrue(other.supportsPreference)
        let remaining = try XCTUnwrap(other.preferenceCaution)
        XCTAssertTrue(remaining.contains("SOCKS5"))
        XCTAssertFalse(remaining.contains("HTTP CONNECT"))
        XCTAssertNil(summary(try sample(http: http, events: replies)).preferenceCaution)

        for ending in ["interrupted", "reset"] {
            socks["latest_request_state"] = ending
            socks["newest_interrupted_request"] = 2
            socks["unresolved_failure_request"] = 2
            let failed = summary(try sample(socks: socks, http: http, events: replies))
            XCTAssertFalse(failed.supportsPreference)
            XCTAssertNil(failed.preferenceCaution)
        }
    }

    func testDelayedDatagramCannotClearAnotherOpenFailure() throws {
        let events = ["udp_admitted": 1, "udp_failed": 2, "udp_first_reply": 3, "udp_first_delivery": 4]
        let late = summary(try sample(events: events))
        XCTAssertFalse(late.supportsPreference)
        XCTAssertTrue(late.udpRecoveryUnknown)
        XCTAssertEqual(late.failureLabel, "UDP open failed · just now")
        let other = try sample(http: [
            "requests": 1, "admitted": 1, "newest_admitted_request": 1,
            "newest_replied_request": 1, "flows_with_reply": 1,
        ], events: events.merging(["tcp_first_reply": 5]) { _, new in new })
        XCTAssertFalse(summary(other).supportsPreference)
    }

    func testUDPFailureRequiresRestartEvenWhileTCPNeedsANewReply() throws {
        let http: Fields = ["handshake_recovery_pending": true]
        let local: Fields = ["http_invalid": 1, "last_failure": "http_request"]
        let tcp = summary(try sample(http: http, local: local, events: ["local_failed": 1]))
        let retry = try XCTUnwrap(tcp.preferenceRecovery(running: true))
        XCTAssertTrue(retry.contains("Open a new TCP connection on HTTP CONNECT"))
        XCTAssertFalse(retry.contains("Restart"))
        let late = ["local_failed": 1, "udp_failed": 2, "udp_first_delivery": 3]
        let both = summary(try sample(http: http, local: local, events: late))
        XCTAssertFalse(both.supportsPreference)
        let restart = try XCTUnwrap(both.preferenceRecovery(running: true))
        XCTAssertTrue(restart.contains("UDP"))
        XCTAssertTrue(restart.contains("Restart the proxy"))
        XCTAssertTrue(restart.contains("HTTP CONNECT"))
        XCTAssertTrue(try XCTUnwrap(both.preferenceRecovery(running: false)).contains("Start this revision again"))
        let udp = summary(try sample(events: ["udp_failed": 1, "udp_first_delivery": 2]))
        XCTAssertFalse(udp.supportsPreference)
        XCTAssertTrue(try XCTUnwrap(udp.preferenceRecovery(running: true)).contains("Restart the proxy"))
        XCTAssertNil(summary(try sample()).preferenceRecovery(running: true))
    }

    func testOlderCoreCannotUseAReplyBeforeTheLastAdmission() throws {
        // Core 1.12 reports the highest request numbers, without relay endings.
        let legacy: Fields = ["unresolved_failure_request": NSNull()]
        let http: Fields = [
            "requests": 2, "admitted": 2, "newest_admitted_request": 2,
            "flows_with_reply": 1, "newest_replied_request": 2, "unresolved_failure_request": NSNull(),
        ]
        // #2 replied before #1 was admitted. A missing confirmation and
        // a clean end without a reply look the same in this report.
        let late = ["tcp_requested": 2, "tcp_first_reply": 4, "tcp_admitted": 5]
        let ambiguous = summary(try sample(socks: legacy, http: http, events: late))
        XCTAssertTrue(ambiguous.tcpRecoveryUnknown)
        XCTAssertFalse(ambiguous.supportsPreference)
        XCTAssertNil(ambiguous.latestFailure)
        XCTAssertTrue(ambiguous.waitingForReplyAfterFailure.isEmpty)
        let laterReply = ["tcp_requested": 2, "tcp_admitted": 4, "tcp_first_reply": 5]
        XCTAssertTrue(summary(try sample(socks: legacy, http: http, events: laterReply)).supportsPreference)
        // Both admissions reached a relay. Only one needs to have replied.
        var active = http
        active["active_relays"] = 2
        XCTAssertTrue(summary(try sample(socks: legacy, http: active, events: late)).supportsPreference)
        // The last admission is global. It could be the still-active SOCKS
        // request or the unexplained HTTP admission. Neither is a known failure.
        let both = ["tcp_requested": 11, "tcp_first_reply": 13, "tcp_admitted": 14]
        let mixed = summary(try sample(socks: active, http: http, events: both))
        XCTAssertTrue(mixed.tcpRecoveryUnknown)
        XCTAssertFalse(mixed.supportsPreference)
        XCTAssertTrue(mixed.waitingForReplyAfterFailure.isEmpty)
        XCTAssertNil(mixed.latestFailure)
        XCTAssertTrue(summary(try sample(socks: active, http: active, events: both)).supportsPreference)
    }

    func testOlderCoreCannotResolveAnAdmissionWithTheOtherListenersReply() throws {
        let idle: Fields = ["unresolved_failure_request": NSNull()]
        var http: Fields = [
            "requests": 2, "admitted": 2, "newest_admitted_request": 2,
            "flows_with_reply": 1, "newest_replied_request": 2, "unresolved_failure_request": NSNull(),
        ]
        // HTTP #2 replied before #1 was admitted. Only SOCKS changes after this reading.
        let initial = try sample(socks: idle, http: http, events: [
            "tcp_requested": 2, "tcp_first_reply": 4, "tcp_admitted": 5,
        ])
        XCTAssertFalse(summary(initial).supportsPreference)
        let socks: Fields = [
            "requests": 1, "admitted": 1, "newest_admitted_request": 1,
            "flows_with_reply": 1, "newest_replied_request": 1, "unresolved_failure_request": NSNull(),
        ]
        let events = ["tcp_requested": 6, "tcp_admitted": 7, "tcp_first_reply": 8]
        let current = try sample(socks: socks, http: http, events: events)
        let check = try XCTUnwrap(ActivityCheck.compare(initial, current, for: .http))
        XCTAssertTrue(check.otherTraffic)
        XCTAssertEqual(check.tcp, .waiting)
        XCTAssertNil(current.local.httpTcp?.latestResult)
        let uncertain = summary(current)
        XCTAssertTrue(uncertain.tcpRecoveryUnknown)
        XCTAssertFalse(uncertain.supportsPreference)
        XCTAssertNil(uncertain.failureLabel)
        XCTAssertTrue(uncertain.waitingForReplyAfterFailure.isEmpty)
        XCTAssertFalse(summary(try sample(socks: http, http: socks, events: events)).supportsPreference)

        // Later cores account for both HTTP relays, even if only one replied.
        http["relay_ends"] = [
            "graceful": 2, "reset": 0, "interrupted": 0, "idle_timeouts": 0,
            "cancelled": 0, "failures_after_reply": 0,
        ]
        XCTAssertTrue(summary(try sample(socks: socks, http: http, events: events)).supportsPreference)
        http["relay_ends"] = nil
        http["flows_with_reply"] = 2
        XCTAssertTrue(summary(try sample(socks: socks, http: http, events: events)).supportsPreference)
    }

    func testOlderCoreCannotAssignTheLatestReplyToTheHighestRequest() throws {
        // HTTP #3 replied before #2 was admitted. A late reply on #1 changes
        // the session time without changing the highest replied request.
        let http: Fields = [
            "requests": 3, "admitted": 3, "newest_admitted_request": 3,
            "flows_with_reply": 2, "newest_replied_request": 3, "unresolved_failure_request": NSNull(),
        ]
        let reading = try sample(http: http, events: [
            "tcp_requested": 4, "tcp_admitted": 7, "tcp_first_reply": 8,
        ])
        XCTAssertTrue(summary(reading).tcpRecoveryUnknown)
        XCTAssertFalse(summary(reading).supportsPreference)
    }

    func testEarlierCoreCannotExplainAMissingRelayAfterAdmission() throws {
        var older: Fields = [
            "requests": 2, "admitted": 2, "newest_admitted_request": 2,
            "flows_with_reply": 1, "newest_replied_request": 1,
        ]
        let events = ["tcp_first_reply": 1, "tcp_admitted": 2]
        XCTAssertFalse(summary(try sample(http: older, events: events)).supportsPreference)
        older["relay_ends"] = [
            "graceful": 1, "reset": 0, "interrupted": 0, "idle_timeouts": 0,
            "cancelled": 0, "failures_after_reply": 0,
        ]
        let ambiguous = summary(try sample(http: older, events: events))
        XCTAssertTrue(ambiguous.tcpRecoveryUnknown)
        XCTAssertFalse(ambiguous.supportsPreference)
        // Reversing which request replied leaves the same missing relay.
        older["newest_replied_request"] = 2
        XCTAssertTrue(summary(try sample(http: older, events: events)).tcpRecoveryUnknown)
        older["active_relays"] = 1
        XCTAssertFalse(summary(try sample(http: older, events: events)).tcpRecoveryUnknown)
    }

    func testLocalFailureSurvivesOtherTrafficAndOnlyANewReplyClearsIt() throws {
        let success: Fields = [
            "requests": 1, "admitted": 1, "newest_admitted_request": 1, "latest_request_state": "replied",
            "flows_with_reply": 1, "newest_replied_request": 1,
        ]
        let local: Fields = ["http_invalid": 1, "last_failure": "http_request"]
        let events = ["local_failed": 1, "tcp_first_reply": 2, "udp_first_delivery": 3]
        var http: Fields = ["handshake_recovery_pending": true]
        let other = try sample(socks: success, http: http, local: local, events: events)
        XCTAssertFalse(summary(other).supportsPreference)
        XCTAssertEqual(summary(other).currentLocalIssue, .http)
        XCTAssertEqual(summary(other).waitingForReplyAfterFailure, ["HTTP CONNECT"])
        let dns = try sample(
            http: http, local: ["http_invalid": 1, "last_failure": "dns_relay", "dns_failures": 1],
            events: ["local_failed": 3])
        XCTAssertEqual(summary(dns).currentLocalIssue, .dns)
        XCTAssertEqual(summary(dns).waitingForReplyAfterFailure, ["HTTP CONNECT"])
        let timeout = try sample(
            socks: success, http: http, local: ["handshake_timeouts": 1, "last_failure": "handshake_timeout"],
            events: events)
        XCTAssertEqual(summary(timeout).currentLocalIssue, .timeout)
        XCTAssertFalse(summary(timeout).supportsPreference)
        http = success
        http["handshake_recovery_pending"] = true
        XCTAssertFalse(summary(try sample(http: http, local: local, events: events)).supportsPreference)
        http["handshake_recovery_pending"] = false
        let recovered = try sample(http: http, local: local, events: events)
        XCTAssertTrue(summary(recovered).supportsPreference)
        XCTAssertNil(summary(recovered).currentLocalIssue)
        http["latest_request_state"] = "local_write_error"
        for key in ["requests", "admitted", "newest_admitted_request", "newest_local_write_error_request",
                    "unresolved_failure_request"] {
            http[key] = 2
        }
        let failed = try sample(socks: success, http: http, local: local, events: events)
        XCTAssertFalse(summary(failed).supportsPreference)
        XCTAssertTrue(summary(failed).tcp.warning)
        let result = try XCTUnwrap(ActivityCheck.compare(recovered, failed, for: .http))
        XCTAssertEqual(result.tcp, .localWriteError)
        XCTAssertEqual(result.writeErrorRequest, 2)
        XCTAssertTrue(result.otherTraffic)
        http["requests"] = 3
        http["admitted"] = 3
        http["newest_admitted_request"] = 3
        http["newest_replied_request"] = 3
        http["flows_with_reply"] = 2
        http["latest_request_state"] = "graceful"
        http["unresolved_failure_request"] = 0
        let fresh = try sample(http: http, local: local, events: ["local_failed": 1, "tcp_first_reply": 4])
        XCTAssertTrue(summary(fresh).supportsPreference)
    }

    func testFinalReadFreezesTheEndingAndAStaleReadingDiscardsIt() throws {
        for state in [ActivityCheck.TCP.requested, .admitted] {
            XCTAssertTrue(state.guidance(finished: true, stateKnown: true).contains("when the check ended"))
            XCTAssertFalse(state.guidance(finished: false, stateKnown: true).contains("when the check ended"))
        }
        let initial = try sample()
        let ended = try sample(socks: [
            "requests": 1, "admitted": 1, "newest_admitted_request": 1, "latest_request_state": "graceful",
        ])
        let start = ContinuousClock.now
        var check = TrafficCheckWindow()
        check.begin(for: .socks)
        for i in 0...9 { check.read(initial, at: start + .seconds(5 * i)) }
        XCTAssertEqual(check.phase, .finishing)
        var stale = check
        stale.read(ended, at: start + .seconds(52))
        XCTAssertNil(stale.result)
        XCTAssertEqual(stale.phase, .incomplete(.status))
        check.read(ended, at: start + .seconds(46))
        check.read(initial, at: start + .seconds(47))
        XCTAssertEqual(check.phase, .complete(46))
        XCTAssertEqual(check.result?.tcp, .noReply)
        let now = Date.now
        let expired = SessionSummary(report: ended, sample: now, read: now, now: now.addingTimeInterval(7))
        XCTAssertTrue(expired.menuLines.isEmpty)
        XCTAssertEqual(expired.tcp.text, "Status unavailable")
    }
}
