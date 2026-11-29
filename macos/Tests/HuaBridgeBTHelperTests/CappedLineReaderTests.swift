import Foundation
import XCTest
@testable import HuaBridgeBTHelper

final class CappedLineReaderTests: XCTestCase {
    /// The pipe must outlive the reader: `Pipe` closes its handles on deinit.
    private func makeReader(_ text: String, limit: Int) -> (CappedLineReader, Pipe) {
        let pipe = Pipe()
        pipe.fileHandleForWriting.write(Data(text.utf8))
        try? pipe.fileHandleForWriting.close()
        return (CappedLineReader(handle: pipe.fileHandleForReading, limit: limit), pipe)
    }

    /// The host keeps stdin open between requests; a line must arrive without EOF or more data.
    func testALineArrivesWhileThePipeStaysOpen() {
        let pipe = Pipe()
        let reader = CappedLineReader(handle: pipe.fileHandleForReading, limit: 64)
        pipe.fileHandleForWriting.write(Data("{\"id\":1}\n".utf8))
        let delivered = expectation(description: "line delivered")
        var line: String?
        Thread {
            line = reader.nextLine()
            delivered.fulfill()
        }.start()
        wait(for: [delivered], timeout: 2)
        XCTAssertEqual(line, "{\"id\":1}")
        try? pipe.fileHandleForWriting.close()
        withExtendedLifetime(pipe) {}
    }

    func testLinesComeBackInOrderAndEOFStopsTheReader() {
        let (reader, pipe) = makeReader("one\ntwo\nthree", limit: 64)
        XCTAssertEqual(reader.nextLine(), "one")
        XCTAssertEqual(reader.nextLine(), "two")
        XCTAssertEqual(reader.nextLine(), "three")
        XCTAssertNil(reader.nextLine())
        withExtendedLifetime(pipe) {}
    }

    func testAnOversizeLineIsDiscardedWithoutLosingTheNextOne() {
        let long = String(repeating: "x", count: 50_000) + "\n{\"id\":1}\n"
        let (reader, pipe) = makeReader(long, limit: 64)
        XCTAssertEqual(reader.nextLine(), "", "the overlong line is never parsed")
        XCTAssertEqual(reader.nextLine(), "{\"id\":1}", "the next line still arrives")
        withExtendedLifetime(pipe) {}
    }

    func testALineAtTheLimitIsAccepted() {
        let exact = String(repeating: "y", count: 32)
        let (reader, pipe) = makeReader(exact, limit: 32)
        XCTAssertEqual(reader.nextLine(), exact)
        withExtendedLifetime(pipe) {}
    }

    func testTheLastLineWithoutANewlineIsReturned() {
        let (reader, pipe) = makeReader("no trailing newline", limit: 64)
        XCTAssertEqual(reader.nextLine(), "no trailing newline")
        withExtendedLifetime(pipe) {}
    }

    func testAnOversizeLineAtEOFBecomesAnEmptyRequest() {
        let (reader, pipe) = makeReader(String(repeating: "z", count: 4_096), limit: 64)
        XCTAssertEqual(reader.nextLine(), "")
        XCTAssertNil(reader.nextLine())
        withExtendedLifetime(pipe) {}
    }
}
