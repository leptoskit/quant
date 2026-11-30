import SwiftUI
import WidgetKit

/// Smart Stack glance and watch-face circular complication for Quant on watchOS.
struct QuantComplicationEntry: TimelineEntry {
    let date: Date
    let badge: String
    let headline: String
}

struct QuantComplicationProvider: TimelineProvider {
    func placeholder(in _: Context) -> QuantComplicationEntry {
        QuantComplicationEntry(date: .now, badge: "72", headline: "Recording")
    }

    func getSnapshot(in _: Context, completion: @escaping (QuantComplicationEntry) -> Void) {
        completion(loadEntry())
    }

    func getTimeline(
        in _: Context,
        completion: @escaping (Timeline<QuantComplicationEntry>) -> Void
    ) {
        let entry = loadEntry()
        let next = Calendar.current.date(byAdding: .minute, value: 15, to: .now) ?? .now
        completion(Timeline(entries: [entry], policy: .after(next)))
    }

    private static let appGroupSuite = "group.dev.leptoskit.quant"

    private func loadEntry() -> QuantComplicationEntry {
        let defaults = UserDefaults(suiteName: Self.appGroupSuite)
        let badge = defaults?.string(forKey: "quant.watch.badge") ?? "–"
        let headline = defaults?.string(forKey: "quant.watch.headline") ?? "No recent reading"
        return QuantComplicationEntry(date: .now, badge: badge, headline: headline)
    }
}

struct QuantComplicationView: View {
    let entry: QuantComplicationEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        switch family {
        case .accessoryCircular:
            VStack(spacing: 1) {
                Text("Q").font(.caption2.bold())
                Text(entry.badge).font(.caption.monospacedDigit())
            }
        case .accessoryInline:
            Text(entry.headline)
        default:
            VStack(alignment: .leading, spacing: 2) {
                Text("Quant").font(.caption2.bold())
                Text(entry.headline).font(.caption)
            }
        }
    }
}

@main
struct QuantWatchComplication: Widget {
    let kind: String = "dev.leptoskit.quant.complication"

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: QuantComplicationProvider()) { entry in
            QuantComplicationView(entry: entry)
                .containerBackground(for: .widget) { Color.clear }
        }
        .configurationDisplayName("Quant")
        .description("Shows Quant watch recording status and latest heart rate.")
        .supportedFamilies([.accessoryCircular, .accessoryRectangular, .accessoryInline])
    }
}
