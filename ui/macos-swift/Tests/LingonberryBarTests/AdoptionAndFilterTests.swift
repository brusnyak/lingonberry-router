import XCTest
@testable import LingonberryBar

final class AdoptionAndFilterTests: XCTestCase {
    func testDecodesAdoptionResponse() throws {
        let json = """
        {"days":7,"clients":[
          {"client":"codex","calls":2,"tools":{"lb_run":2},"last_call":"2026-12-05T10:00:00Z"},
          {"client":"claude","calls":5,"tools":{"lb_brief":3,"lb_run":2},"last_call":"2026-12-06T09:00:00Z"}
        ]}
        """.data(using: .utf8)!
        let r = try JSONDecoder().decode(AdoptionResponse.self, from: json)
        XCTAssertEqual(r.days, 7)
        XCTAssertEqual(r.sortedClients.map(\.client), ["claude", "codex"])
        XCTAssertEqual(r.sortedClients[0].toolsSummary, "lb_brief 3, lb_run 2")
    }

    func testDecodesEmptyAdoption() throws {
        let r = try JSONDecoder().decode(AdoptionResponse.self, from: Data(#"{"days":7,"clients":[]}"#.utf8))
        XCTAssertTrue(r.clients.isEmpty)
    }

    private func session(_ id: String) throws -> SessionRow {
        let j = #"{"id":"\#(id)","ts":1.0,"prompt":"p","worker":"w","state":"done","duration_s":1.0,"steps":[]}"#
        return try JSONDecoder().decode(SessionRow.self, from: Data(j.utf8))
    }

    func testFilterHidesTestRunsByDefault() throws {
        let all = [try session("a"), try session("b"), try session("c")]
        let real = SessionFiltering.visible(all, realIDs: ["a", "c"], showTests: false)
        XCTAssertEqual(real.map(\.id), ["a", "c"])
    }

    func testFilterShowsAllWhenToggledOrNotLoaded() throws {
        let all = [try session("a"), try session("b")]
        XCTAssertEqual(SessionFiltering.visible(all, realIDs: ["a"], showTests: true).count, 2)
        XCTAssertEqual(SessionFiltering.visible(all, realIDs: nil, showTests: false).count, 2)
    }
}
