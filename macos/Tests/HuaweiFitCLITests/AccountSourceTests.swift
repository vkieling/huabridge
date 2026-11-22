import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class AccountSourceTests: XCTestCase {
    func testReadsKeyAndIgnoresCommentAndBareLines() {
        let contents = """
        HUAWEI_USER_ID=1234567890123

        # userId:"9999999999999"
        9999999999999
        """
        XCTAssertEqual(HuaweiAccountSource.value(in: contents), "1234567890123")
    }

    func testQuotesExportAndTrailingComment() {
        XCTAssertEqual(HuaweiAccountSource.value(in: "export HUAWEI_USER_ID=\"42\""), "42")
        XCTAssertEqual(HuaweiAccountSource.value(in: "HUAWEI_USER_ID='42'"), "42")
        XCTAssertEqual(HuaweiAccountSource.value(in: "HUAWEI_USER_ID = 42 # mine"), "42")
        XCTAssertNil(HuaweiAccountSource.value(in: "OTHER=1\n# HUAWEI_USER_ID=42"))
    }

    func testEnvironmentWinsAndInvalidValuesAreRejected() throws {
        let empty = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: empty, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: empty) }

        XCTAssertEqual(try HuaweiAccountSource.resolve(environment: ["HUAWEI_USER_ID": "777"], startDirectory: empty).source, "environment")
        XCTAssertThrowsError(try HuaweiAccountSource.resolve(environment: ["HUAWEI_USER_ID": "12ab"], startDirectory: empty)) {
            XCTAssertEqual($0 as? HuaweiAccountSourceError, .invalidValue(source: "environment"))
        }
    }

    func testFindsNearestDotEnvWalkingUp() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let child = root.appendingPathComponent("a/b")
        try FileManager.default.createDirectory(at: child, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "HUAWEI_USER_ID=555\n".write(to: root.appendingPathComponent(".env"), atomically: true, encoding: .utf8)

        let resolved = try HuaweiAccountSource.resolve(environment: [:], startDirectory: child)
        XCTAssertEqual(resolved.accountID, "555")
        XCTAssertTrue(resolved.source.hasSuffix("/.env"))
    }
}
