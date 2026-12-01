import Foundation
import WidgetKit

@main
struct ComplicationTests {
    static func main() throws {
        let container = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: container) }

        let store = ComplicationStore(container: container)
        let provider = QuantComplicationProvider(store: store)
        var reloads = 0
        let publisher = ComplicationPublisher(store: store) { reloads += 1 }
        let start = Date(timeIntervalSince1970: 1_700_000_000)
        let first = Data(#"{"bpm":72,"measuredAtMs":1700000000000}"#.utf8)
        let sameRate = Data(#"{"bpm":72,"measuredAtMs":1700000020000}"#.utf8)
        let newRate = Data(#"{"bpm":74,"measuredAtMs":1700000030000}"#.utf8)
        let clear = Data("null".utf8)

        precondition(provider.timeline(at: start).entries.allSatisfy { $0.bpm == nil })
        try publisher.publish(payload: first, at: start)
        try publisher.publish(payload: first, at: start)
        let after20 = start.addingTimeInterval(20)
        try publisher.publish(payload: sameRate, at: after20)
        precondition(reloads == 1)
        precondition(provider.snapshot(at: after20, isPreview: true).bpm == nil)
        precondition(provider.timeline(at: after20, isPreview: true).entries.map(\.bpm) == [nil])
        precondition(provider.snapshot(at: after20, isPreview: false).bpm == 72)

        let after30 = start.addingTimeInterval(30)
        try publisher.publish(payload: newRate, at: after30)
        let expires = after30.addingTimeInterval(ComplicationSnapshot.lifetime)
        let timeline = provider.timeline(at: after30)
        precondition(timeline.entries.map(\.bpm) == [74, nil])
        precondition(timeline.entries.last?.date == expires)
        precondition(timeline.policy == .atEnd)
        precondition(provider.timeline(at: expires).entries.map(\.bpm) == [nil])
        precondition(provider.timeline(at: start).entries.map(\.bpm) == [nil])
        precondition(reloads == 2)

        try publisher.publish(payload: clear, at: after30)
        try publisher.publish(payload: clear, at: after30)
        precondition(store.read() == nil)
        precondition(provider.timeline(at: after30).entries.map(\.bpm) == [nil])
        precondition(reloads == 3)
        try publisher.publish(payload: first, at: expires)
        precondition(store.read() == nil && reloads == 3)
        precondition(QuantComplicationProvider(store: ComplicationStore(container: nil))
            .snapshot(at: after30, isPreview: false).bpm == nil)
        print("PASS: complication publication, preview, reload deduplication, clear and expiry")
    }
}
