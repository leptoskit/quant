import Foundation

struct ComplicationSnapshot: Codable, Equatable {
    static let kind = "dev.leptoskit.quant.complication"
    static let lifetime: TimeInterval = 5 * 60

    let bpm: UInt16
    let measuredAtMs: Int64

    private var measuredAt: Date {
        Date(timeIntervalSince1970: TimeInterval(measuredAtMs) / 1000)
    }

    var expiresAt: Date { measuredAt.addingTimeInterval(Self.lifetime) }

    func isCurrent(at date: Date) -> Bool {
        bpm > 0 && measuredAtMs > 0 && measuredAt <= date && date < expiresAt
    }
}

struct ComplicationStore {
    let container: URL?

    init(container: URL? = FileManager.default.containerURL(
        forSecurityApplicationGroupIdentifier: "group.dev.leptoskit.quant"
    )) {
        self.container = container
    }

    private var file: URL? {
        container?.appending(path: "WatchFace/reading.json")
    }

    func read() -> ComplicationSnapshot? {
        guard let file, let bytes = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode(ComplicationSnapshot.self, from: bytes)
    }

    func write(_ snapshot: ComplicationSnapshot) throws {
        guard let file else { throw CocoaError(.fileNoSuchFile) }
        var directory = file.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var attributes = URLResourceValues()
        attributes.isExcludedFromBackup = true
        try directory.setResourceValues(attributes)
        try JSONEncoder().encode(snapshot).write(to: file, options: [.atomic, .completeFileProtection])
    }

    func clear() throws -> Bool {
        guard let file else { return false }
        do {
            try FileManager.default.removeItem(at: file)
            return true
        } catch let error as CocoaError where error.code == .fileNoSuchFile {
            return false
        }
    }
}

struct ComplicationPublisher {
    let store: ComplicationStore
    let reload: () -> Void

    func publish(payload: Data, at now: Date = .now) throws {
        let snapshot = try JSONDecoder().decode(ComplicationSnapshot?.self, from: payload)
        try publish(snapshot, at: now)
    }

    func publish(_ snapshot: ComplicationSnapshot?, at now: Date = .now) throws {
        guard let snapshot, snapshot.isCurrent(at: now) else {
            if try store.clear() { reload() }
            return
        }

        let previous = store.read()
        guard previous != snapshot else { return }
        try store.write(snapshot)
        if previous?.bpm != snapshot.bpm || previous?.isCurrent(at: now) != true {
            reload()
        }
        // A later sample at the same rate extends freshness on disk. The
        // timeline already asks for a refresh when its current sample expires.
    }
}
