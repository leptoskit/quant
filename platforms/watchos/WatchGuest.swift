import CLeptosKitBridge
import Foundation
import LeptosKitBridge
import SwiftUI
import WidgetKit

/// Owns a single app for the watch scene. Wasm and layout run on the SDK guest thread.
@MainActor
final class WatchGuest: ObservableObject {
    enum Phase {
        case loading
        case ready([WatchControl])
        case failed(String)
    }

    @Published private(set) var phase: Phase = .loading
    private var app: NativeAppLifecycle?
    private var guest: OpaquePointer?
    private var lastSize: CGSize?
    private let requests = NativeRequestExecutor()
    private let complication = WatchComplicationPlugin()
    private var presentation = WatchPresentation()

    isolated deinit {
        close()
    }

    func layout(_ size: CGSize, bundle: Bundle = .main) {
        guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
              size != lastSize else { return }
        if case .failed = phase {
            return
        }

        do {
            let width = Float(size.width)
            let height = Float(size.height)

            if let guest {
                try check(lk_guest_resize(guest, width, height, true))
            } else {
                let guest = try open(bundle: bundle)
                try check(lk_guest_start(guest, width, height))
                try check(lk_guest_resize(guest, width, height, true))
            }

            lastSize = size
        } catch {
            fail(error)
        }
    }

    func press(_ control: WatchControl) {
        guard let guest, case let .ready(controls) = phase,
              control.kind == .button, control.enabled, controls.contains(control) else { return }

        // Press (0) is the SDK event that invokes the guest's typed on_press handler.
        if lk_guest_event(guest, control.id, 0, nil, 0) < 0 {
            fail(guestError(guest))
        }
    }

    static func packagedWasm(in bundle: Bundle) throws -> Data {
        guard let url = bundle.url(forResource: "app", withExtension: "wasm", subdirectory: "bundle") else {
            throw NativeAppError(message: "The packaged watch guest is missing.")
        }

        return try Data(contentsOf: url)
    }

    private func open(bundle: Bundle) throws -> OpaquePointer {
        let wasm = try Self.packagedWasm(in: bundle)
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
        let raw = dataPath.withUnsafeBufferPointer { data in
            cachePath.withUnsafeBufferPointer { cache in
                var context = lk_app_context(
                    data_dir: data.baseAddress, data_dir_len: data.count,
                    cache_dir: cache.baseAddress, cache_dir_len: cache.count,
                    platform_vm: nil, platform_context: nil, release_platform_context: nil
                )

                return wasm.withUnsafeBytes {
                    leptoskit_app_create_with_context(
                        $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &context, &error
                    )
                }
            }
        }

        guard let raw else {
            throw NativeAppError(message: Self.message(error, fallback: "Cannot load the watch guest."))
        }

        let app = try NativeAppLifecycle(taking: raw)
        self.app = app
        guard let bridge = lk_app_plugins(raw) else { throw PluginError.native }
        try GeneratedWatchPlugins.register(dispatcher: requests.dispatcher, bridge: bridge)
        try requests.dispatcher.register(complication, on: bridge)

        guard lk_app_enable_timers(raw) == 0 else {
            throw NativeAppError(message: Self.message(lk_app_error(raw), fallback: "Cannot enable watch timers."))
        }

        app.onWake = { [weak self] in
            if let guest = self?.guest {
                _ = lk_guest_wake(guest)
            }
        }
        requests.onCapacity = { [weak self] in
            // A Swift plugin may complete inline while its request is still being dispatched.
            DispatchQueue.main.async { self?.dispatchRequests() }
        }
        requests.onCompletion = { [weak self] id, result in self?.complete(id, result) }

        let notification = Unmanaged.passRetained(WatchGuestNotification { [weak self] in self?.drain() })
        let callbacks = lk_guest_callbacks(
            context: notification.toOpaque(),
            notify: { context in
                guard let context else { return }
                let notification = Unmanaged<WatchGuestNotification>.fromOpaque(context).takeUnretainedValue()
                DispatchQueue.main.async { notification.drain() }
            },
            release: { context in
                if let context {
                    Unmanaged<WatchGuestNotification>.fromOpaque(context).release()
                }
            }
        )

        guard let guest = lk_guest_spawn(raw, callbacks) else {
            notification.release()
            throw NativeAppError(message: "Cannot start the watch guest thread.")
        }

        self.guest = guest
        return guest
    }

    private func drain() {
        guard let guest else { return }
        lk_guest_ack(guest)

        do {
            guard lk_guest_failed(guest) == 0 else { throw guestError(guest) }

            while case let id = lk_guest_next_cancelled(guest), id != 0 {
                guard id > 0 else { throw guestError(guest) }
                requests.cancel(UInt64(id))
            }

            try takeRequests(guest)
            var changed = false

            while true {
                let buffer = NativeBuffer(taking: lk_guest_take_render(guest))

                guard buffer.count > 0 else { break }
                try presentation.apply(buffer.withUnsafeBytes { try Transaction(binary: $0) })
                changed = true
            }

            if changed, let controls = try presentation.controls() {
                if case let .ready(previous) = phase, previous == controls {
                    return
                }
                phase = .ready(controls)
            }
        } catch {
            fail(error)
        }
    }

    private func dispatchRequests() {
        guard let guest else { return }

        do {
            try takeRequests(guest)
        } catch {
            fail(error)
        }
    }

    private func takeRequests(_ guest: OpaquePointer) throws {
        while requests.canTakeRequest {
            var request = lk_request()
            var worker: OpaquePointer?
            var future: OpaquePointer?
            let status = lk_guest_next_request(guest, &request, &worker, &future)

            guard status != 0 else { return }
            try check(status)
            let operation = NativeRustOperation(worker: worker, job: future)
            try requests.dispatch(request) { _ in operation }
        }
    }

    private func complete(_ id: UInt64, _ result: NativeRequestResult) {
        guard let guest, !Task.isCancelled else { return }

        switch result {
        case let .worker(reply):
            _ = reply.complete(onGuest: guest, id: id)
        case let .native(.success(data)):
            _ = data.withUnsafeBytes {
                lk_guest_complete(guest, id, 0, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
            }
        case let .native(.failure(error)):
            let code = (error as? PluginError)?.rawValue ?? PluginError.native.rawValue
            _ = lk_guest_complete(guest, id, code, nil, 0)
        }
    }

    private func check(_ status: Int32) throws {
        guard status >= 0 else {
            if let guest {
                throw guestError(guest)
            }
            throw PluginError.native
        }
    }

    private func guestError(_ guest: OpaquePointer) -> NativeAppError {
        NativeAppError(message: Self.message(lk_guest_error(guest), fallback: "The watch guest stopped."))
    }

    private static func message(_ raw: lk_buffer, fallback: String) -> String {
        let buffer = NativeBuffer(taking: raw)
        guard buffer.count > 0, let message = try? buffer.utf8(), !message.isEmpty else { return fallback }

        return message
    }

    private func fail(_ error: Error) {
        NativeLog.error(NativeLog.bridge, "The watch guest failed", error)
        try? complication.publisher.publish(nil)
        close()
        phase = .failed(error.localizedDescription)
    }

    private func close() {
        requests.close()

        if let guest {
            self.guest = nil
            if lk_guest_stop(guest) != 0 {
                NativeLog.warn(NativeLog.bridge, "The watch guest thread stopped abnormally")
            }
        }

        app?.beginClose()
        app = nil
    }
}

private struct WatchComplicationPlugin: NativePlugin {
    let name = "quant-watch-complication"
    let methods: [UInt32] = [1]
    let publisher = ComplicationPublisher(store: ComplicationStore()) {
        WidgetCenter.shared.reloadTimelines(ofKind: ComplicationSnapshot.kind)
    }

    func invoke(method _: UInt32, payload: NativeBuffer) async throws -> Data {
        do {
            try payload.withUnsafeBytes { try publisher.publish(payload: Data($0)) }
        } catch is DecodingError {
            throw PluginError.invalidArgument
        } catch {
            throw PluginError.native
        }
        return Data()
    }
}

/// The guest can signal from its worker thread. Only the queued main-actor closure touches the app.
private final class WatchGuestNotification: Sendable {
    let drain: @MainActor @Sendable () -> Void

    init(_ drain: @escaping @MainActor @Sendable () -> Void) {
        self.drain = drain
    }
}
