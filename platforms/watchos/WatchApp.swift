import CLeptosKitBridge
import LeptosKitBridge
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
    @State private var diagnostic: String?

    var body: some View {
        Group {
            if let diagnostic {
                ContentUnavailableView(
                    "Quant unavailable",
                    systemImage: "exclamationmark.circle",
                    description: Text(diagnostic)
                )
            } else {
                ProgressView()
            }
        }
        .task {
            do {
                try prepareGuest()
            } catch {
                NativeLog.error(NativeLog.bridge, "Cannot open the watch guest", error)
                diagnostic = error.localizedDescription
            }
        }
    }

    @MainActor
    private func prepareGuest() throws {
        guard let wasmURL = Bundle.main.url(
            forResource: "app", withExtension: "wasm", subdirectory: "bundle"
        ) else {
            throw NativeAppError(message: "The packaged watch guest is missing.")
        }

        let wasm = try Data(contentsOf: wasmURL)
        let manager = FileManager.default
        let dataURL = try manager.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        let cacheURL = try manager.url(
            for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        let dataPath = Array(dataURL.path.utf8)
        let cachePath = Array(cacheURL.path.utf8)

        var error = lk_buffer()
        let app = dataPath.withUnsafeBufferPointer { data in
            cachePath.withUnsafeBufferPointer { cache in
                var context = lk_app_context(
                    data_dir: data.baseAddress, data_dir_len: data.count,
                    cache_dir: cache.baseAddress, cache_dir_len: cache.count,
                    platform_vm: nil, platform_context: nil, release_platform_context: nil
                )
                return wasm.withUnsafeBytes { bytes in
                    leptoskit_app_create_with_context(
                        bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, &context, &error
                    )
                }
            }
        }
        guard let app else {
            throw try NativeAppError(message: NativeBuffer(taking: error).utf8())
        }

        let dispatcher = NativeDispatcher()
        defer {
            dispatcher.close()
            lk_app_destroy(app)
        }
        guard let bridge = lk_app_plugins(app) else { throw PluginError.native }
        try GeneratedWatchPlugins.register(dispatcher: dispatcher, bridge: bridge)

        // Keep the guest inert until a watch renderer can handle its transactions and events.
        throw NativeAppError(message: "This SDK has no Apple Watch renderer.")
    }
}
