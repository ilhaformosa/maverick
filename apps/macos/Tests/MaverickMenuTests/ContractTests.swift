import XCTest

@testable import MaverickMenu

final class ContractTests: XCTestCase {
    func testSuggestionsRespectSavedNames() throws {
        var catalog = Catalog()
        XCTAssertEqual(catalog.suggestedName, "Profile 1")
        catalog.profiles.append(Profile(id: UUID(), name: "profile 2", source: .yaml, imported: .now))
        XCTAssertEqual(catalog.suggestedName, "Profile 3")
        XCTAssertThrowsError(try catalog.checkedName("  Profile 2 "))
        XCTAssertThrowsError(try catalog.checkedName("New\nLine"))
    }
    func testPortReviewUsesTheMostRecentStartInThisFamily() throws {
        let now = Date.now
        let original = Profile(
            id: UUID(), name: "Original", source: .yaml, imported: now,
            lastStarted: now, lastReply: now, lastPorts: Ports(socks: 1, http: 2, dns: nil))
        let update = Profile(
            id: UUID(), name: "Update", source: .yaml, imported: now,
            family: original.id, revision: 2)
        let other = Profile(
            id: UUID(), name: "Other", source: .yaml, imported: now,
            lastStarted: now.addingTimeInterval(5), lastPorts: Ports(socks: 8, http: nil, dns: nil))
        let catalog = Catalog(profiles: [original, update, other])
        XCTAssertNil(catalog.lastSuccessful, "Earlier unclassified history cannot prove local delivery")
        XCTAssertNotNil(original.lastReply)
        XCTAssertEqual(catalog.lastStart(in: update)?.lastPorts, original.lastPorts)
        let current = Ports(socks: 3, http: nil, dns: 4)
        XCTAssertEqual(try current.changes(from: XCTUnwrap(original.lastPorts)), [
            "SOCKS5  1 → 3", "HTTP  2 → Off", "DNS  Off → 4",
        ])
        XCTAssertTrue(current.changes(from: current).isEmpty)
    }

    func testMovingAProfilePreservesHistoryAndVisibleOrder() throws {
        let first = Profile(id: UUID(), name: "Original", source: .yaml, imported: .now)
        let other = Profile(id: UUID(), name: "Other", source: .yaml, imported: .now)
        let latest = Profile(
            id: UUID(), name: "Updated", source: .yaml, imported: .now,
            family: first.id, revision: 2, trial: true)
        let original = [first, other, latest]
        var catalog = Catalog(profiles: original, selectedID: latest.id)
        catalog.move(first, by: 1)
        XCTAssertEqual(catalog.profiles, original)
        XCTAssertEqual(catalog.sidebar, [other, latest])
        XCTAssertEqual(catalog.orderedRevisions, [other, latest, first])
        let persisted = try JSONEncoder().encode(catalog)
        catalog = try JSONDecoder().decode(Catalog.self, from: persisted)
        try catalog.select(other.id)
        XCTAssertEqual(catalog.sidebar, [other, first])
        catalog.move(latest, by: -1)
        XCTAssertEqual(catalog.sidebar, [first, other])
        XCTAssertEqual(catalog.revisions(of: latest), [latest, first])
        XCTAssertEqual(catalog.selected, other)
    }

    func testTrialSelectionIsSeparateFromThePreferredRevision() throws {
        let current = Profile(id: UUID(), name: "One", source: .yaml, imported: .now)
        let trial = Profile(
            id: UUID(), name: "Two", source: .portable, imported: .now, family: current.id, revision: 2,
            trial: true)
        let other = Profile(id: UUID(), name: "Other", source: .yaml, imported: .now)
        var library = Catalog(profiles: [current, other, trial])
        try library.select(trial.id)
        XCTAssertEqual(library.sidebar, [trial, other])
        XCTAssertEqual(library.selected?.revisionLabel, "Trial revision 2")
        XCTAssertEqual(library.alternative(to: trial)?.revisionLabel, "Revision 1")
        XCTAssertTrue(library.needsReview(current))
        XCTAssertTrue(library.needsReview(trial))
        XCTAssertThrowsError(try library.prefer(trial, verifiedRevision: trial.id))
        try library.select(other.id)
        XCTAssertEqual(library.sidebar, [current, other])
        try library.select(trial.id)
        try library.change(trial.id) { $0.lastUDPDelivery = .now }
        XCTAssertThrowsError(try library.prefer(trial, verifiedRevision: nil), "A saved reply alone cannot confirm this run")
        XCTAssertThrowsError(try library.prefer(trial, verifiedRevision: current.id))
        try library.prefer(trial, verifiedRevision: trial.id)
        XCTAssertEqual(library.selected?.revisionLabel, "Preferred revision 2")
        XCTAssertFalse(library.needsReview(try XCTUnwrap(library.selected)))
        try library.select(other.id)
        XCTAssertEqual(library.sidebar.first?.id, trial.id)
        try library.select(current.id)
        XCTAssertEqual(library.sidebar.first?.id, current.id)
        XCTAssertEqual(library.profiles.first { $0.preferred == true }?.id, trial.id)
        XCTAssertEqual(library.alternative(to: current)?.revisionLabel, "Preferred revision 2")
        try library.select(other.id)
        try library.change(trial.id) { $0.archived = true }
        XCTAssertEqual(library.sidebar.first?.id, current.id)
        XCTAssertNil(library.alternative(to: current))
        XCTAssertTrue(library.needsReview(current))
        XCTAssertEqual(library.selectedID, other.id)
    }

    func testMissingEvidenceAndUnknownVersionsStayUnavailable() throws {
        for invalid in [
            #"{"interface":1,"state":"listening","listeners":{"socks":"127.0.0.1:4"}}"#,
            #"{"interface":2,"state":"listening"}"#,
            #"{"interface":1,"state":"stopped"}"#,
            #"{"interface":1,"state":"error","reason":"not-a-known-category"}"#,
            "a regular log line",
        ] {
            XCTAssertThrowsError(try ClientStatus.read(Data(invalid.utf8), version: "unavailable"))
        }
        let busy = Data(#"{"interface":1,"state":"error","reason":"address_in_use"}"#.utf8)
        XCTAssertThrowsError(try ClientStatus.read(busy, version: "unavailable")) { error in
            XCTAssertEqual(error as? LocalIssue, .addressInUse)
        }
        let newer = Event(sequence: 9, ageMs: 0)
        XCTAssertTrue(newer.follows(Event(sequence: 8, ageMs: 0)))
        XCTAssertFalse(newer.follows(Event(sequence: 10, ageMs: 0)))
    }

    func testListenerScopes() throws {
        try Listeners(socks: "127.0.0.1:1234", http: "[::1]:42", dns: nil).validate()
        XCTAssertThrowsError(try Listeners(socks: "0.0.0.0:80", http: nil, dns: nil).validate())
        XCTAssertThrowsError(try Listeners(socks: "127.0.0.1:0", http: nil, dns: nil).validate())
    }
}
