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
