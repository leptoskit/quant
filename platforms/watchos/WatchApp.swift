import SwiftUI
import WatchKit

@main
struct QuantWatchApp: App {
    @WKApplicationDelegateAdaptor(QuantWatchDelegate.self) var delegate

    var body: some Scene {
        WindowGroup {
            QuantWatchRootView()
        }
    }
}

final class QuantWatchDelegate: NSObject, WKApplicationDelegate {
    func applicationDidFinishLaunching() {
        excludeAppDataFromBackup()
        // Note: WatchSyncPlugin activates WCSession.default after attaching
        // its delegate so incoming messages and transfers are never dropped.
    }

    private func excludeAppDataFromBackup() {
        do {
            var support = try FileManager.default.url(
                for: .applicationSupportDirectory,
                in: .userDomainMask,
                appropriateFor: nil,
                create: true
            )
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try support.setResourceValues(values)
        } catch {
            // Best-effort backup exclusion.
        }
    }
}

struct QuantWatchRootView: View {
    @StateObject private var guest = WatchGuest()

    var body: some View {
        GeometryReader { geometry in
            Group {
                switch guest.phase {
                case .loading:
                    ProgressView("Opening whelmo")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                case let .ready(controls):
                    QuantWatchScreen(controls: controls, press: guest.press)
                case let .failed(diagnostic):
                    ScrollView {
                        ContentUnavailableView(
                            "whelmo unavailable",
                            systemImage: "exclamationmark.circle",
                            description: Text(verbatim: diagnostic)
                        )
                    }
                }
            }
            .onChange(of: geometry.size, initial: true) { _, size in
                guest.layout(size)
            }
        }
        .preferredColorScheme(.dark)
    }
}
