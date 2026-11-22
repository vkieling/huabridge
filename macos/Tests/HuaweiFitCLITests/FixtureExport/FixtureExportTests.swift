import Foundation
import XCTest

/// Writes `fixtures/**` when `EXPORT_FIXTURES=1` and otherwise proves the committed fixtures are
/// byte-identical to what the current Swift code produces.
final class FixtureExportTests: XCTestCase {
    private var fixturesRoot: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // FixtureExport/
            .deletingLastPathComponent() // HuaweiFitCLITests/
            .deletingLastPathComponent() // Tests/
            .deletingLastPathComponent() // macos/
            .deletingLastPathComponent() // repository root
            .appendingPathComponent("fixtures", isDirectory: true)
    }

    func testFixtureCatalogCoversEveryRequiredSuite() throws {
        let suites = try FixtureCatalog.suites()
        let identifiers = Set(suites.map(\.identifier))
        XCTAssertEqual(identifiers.count, suites.count, "duplicate suite identifier")
        XCTAssertEqual(identifiers, FixtureCatalog.expectedIdentifiers)
        for suite in suites {
            XCTAssertFalse(suite.cases.isEmpty, "\(suite.identifier) has no cases")
            let names = Set(suite.cases.map(\.name))
            XCTAssertEqual(names.count, suite.cases.count, "\(suite.identifier) has duplicate case names")
            for item in suite.cases {
                XCTAssertFalse(item.name.isEmpty)
                XCTAssertFalse(item.source.isEmpty, "\(suite.identifier)/\(item.name) has no source")
            }
        }
    }

    func testCommittedFixturesMatchSwiftSources() throws {
        let suites = try FixtureCatalog.suites()
        let export = ProcessInfo.processInfo.environment["EXPORT_FIXTURES"] == "1"
        let fileManager = FileManager.default
        var expectedPaths: Set<String> = []
        var problems: [String] = []

        for suite in suites {
            let groupDirectory = fixturesRoot.appendingPathComponent(suite.group, isDirectory: true)
            let url = groupDirectory.appendingPathComponent("\(suite.name).json")
            expectedPaths.insert("\(suite.group)/\(suite.name).json")
            let document = try FixtureJSON.encode(suite.dictionary)
            let secondEncoding = try FixtureJSON.encode(suite.dictionary)
            guard document == secondEncoding else {
                problems.append("\(suite.identifier) does not encode deterministically")
                continue
            }
            if export {
                try fileManager.createDirectory(at: groupDirectory, withIntermediateDirectories: true)
                try document.write(to: url, options: .atomic)
            } else {
                guard let committed = try? Data(contentsOf: url) else {
                    problems.append("\(suite.group)/\(suite.name).json is missing")
                    continue
                }
                if committed != document {
                    problems.append("\(suite.group)/\(suite.name).json is stale")
                }
            }
        }

        if fileManager.fileExists(atPath: fixturesRoot.path) {
            let enumerator = fileManager.enumerator(at: fixturesRoot, includingPropertiesForKeys: nil)
            while let item = enumerator?.nextObject() as? URL {
                guard item.pathExtension == "json" else { continue }
                let relative = item.path.replacingOccurrences(of: fixturesRoot.path + "/", with: "")
                // fixtures/sim/ is written by `huawei-sim-helper export`, not by FixtureExport.
                if relative.hasPrefix("sim/") { continue }
                if !expectedPaths.contains(relative) {
                    problems.append("\(relative) has no producer in FixtureExport")
                }
            }
        } else if !export {
            problems.append("fixtures/ directory is missing")
        }

        XCTAssertTrue(
            problems.isEmpty,
            (problems + ["Run: EXPORT_FIXTURES=1 swift test --filter FixtureExport"]).joined(separator: "\n")
        )
    }
}
