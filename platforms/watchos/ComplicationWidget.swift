import SwiftUI
import WidgetKit

/// Smart Stack glance and watch-face circular complication for Quant on watchOS.
struct QuantComplicationEntry: TimelineEntry {
    let date: Date
    var bpm: UInt16? = nil
}

struct QuantComplicationProvider: TimelineProvider {
    var store = ComplicationStore()

    func placeholder(in _: Context) -> QuantComplicationEntry {
        QuantComplicationEntry(date: .now)
    }

    func getSnapshot(in context: Context, completion: @escaping (QuantComplicationEntry) -> Void) {
        completion(snapshot(at: .now, isPreview: context.isPreview))
    }

    func getTimeline(
        in context: Context,
        completion: @escaping (Timeline<QuantComplicationEntry>) -> Void
    ) {
        completion(timeline(at: .now, isPreview: context.isPreview))
    }

    func snapshot(at date: Date, isPreview: Bool) -> QuantComplicationEntry {
        guard !isPreview, let reading = currentReading(at: date) else {
            return QuantComplicationEntry(date: date)
        }
        return QuantComplicationEntry(date: date, bpm: reading.bpm)
    }

    func timeline(at date: Date, isPreview: Bool = false) -> Timeline<QuantComplicationEntry> {
        guard !isPreview, let reading = currentReading(at: date) else {
            return Timeline(entries: [QuantComplicationEntry(date: date)], policy: .never)
        }
        return Timeline(entries: [
            QuantComplicationEntry(date: date, bpm: reading.bpm),
            QuantComplicationEntry(date: reading.expiresAt),
        ], policy: .atEnd)
    }

    private func currentReading(at date: Date) -> ComplicationSnapshot? {
        guard let reading = store.read(), reading.isCurrent(at: date) else { return nil }
        return reading
    }
}

#if os(watchOS)
struct QuantComplicationView: View {
    let entry: QuantComplicationEntry
    @Environment(\.widgetFamily) private var family
    @Environment(\.redactionReasons) private var redactionReasons

    private var bpm: UInt16? {
        redactionReasons.contains(.privacy) ? nil : entry.bpm
    }

    @ViewBuilder private var headline: some View {
        if bpm != nil {
            Text("Recording").privacySensitive()
        } else {
            Text("No recent reading")
        }
    }

    var body: some View {
        switch family {
        case .accessoryCircular:
            VStack(spacing: 1) {
                Text("W").font(.caption2.bold())
                if let bpm {
                    Text(bpm.formatted())
                        .font(.caption.monospacedDigit())
                        .accessibilityLabel("\(bpm) beats per minute")
                        .privacySensitive()
                } else {
                    Text("–").font(.caption).accessibilityLabel("No recent reading")
                }
            }
        case .accessoryInline:
            headline
        default:
            VStack(alignment: .leading, spacing: 2) {
                Text("whelmo").font(.caption2.bold())
                headline.font(.caption)
            }
        }
    }
}

@main
struct QuantWatchComplication: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: ComplicationSnapshot.kind, provider: QuantComplicationProvider()) { entry in
            QuantComplicationView(entry: entry)
                .containerBackground(for: .widget) { Color.clear }
        }
        .configurationDisplayName("whelmo")
        .description("Shows whelmo watch recording status and latest heart rate.")
        .supportedFamilies([.accessoryCircular, .accessoryRectangular, .accessoryInline])
    }
}
#endif
