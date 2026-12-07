import Foundation

/// Why the backend stopped delivering bytes on an open channel.
enum HelperBackendClose: Equatable {
    /// The watch closed RFCOMM; the protocol reports `closed`/`remote` only.
    case remote
    /// A receive-side failure; the protocol reports `error` and then `closed`/`error`.
    case error(HelperErrorCode)
    /// A command was partially written. The write's own result already reports the failure, so
    /// only `closed`/`error` follows.
    case writeFailure(HelperErrorCode)
}

/// Optional timing of the write that just completed.
///
/// Durations and counts only: the helper turns them into the additive `timing` object on a
/// successful `write` result when `HUABRIDGE_UPLOAD_TIMING=1` is set. It never carries payload
/// bytes, names or addresses.
struct HelperWriteStatistics: Equatable {
    /// First fragment submission to the last fragment completion, in seconds.
    let fragmentDuration: TimeInterval
    /// Number of fragments the command was split into.
    let fragments: Int
}

/// The helper's Bluetooth surface. `HelperEngine` talks only to this protocol, so the NDJSON
/// codec and request dispatch can be tested with a fake backend and never touch IOBluetooth.
///
/// The channel is event-driven: the backend delivers bytes and close events through `onData` and
/// `onClosed` on the owner thread, and acknowledges a write from IOBluetooth callbacks. The
/// engine never polls or blocks on the radio.
protocol BluetoothBackend: AnyObject {
    var isOpen: Bool { get }

    /// Statistics for the write whose completion is running now, when the backend measured it.
    ///
    /// Set before the completion closure runs; nil when the write failed before a fragment or the
    /// backend does not measure. `HelperEngine` reads it on success only.
    var lastWriteStatistics: HelperWriteStatistics? { get }

    /// Called on the owner thread for each received chunk, in arrival order.
    var onData: ((Data) -> Void)? { get set }
    /// Called once when an open channel stops being usable.
    var onClosed: ((HelperBackendClose) -> Void)? { get set }

    /// Radio-free diagnostics: only state macOS already holds for this process.
    func diagnose(address: String) -> [String: Any]
    func pairedDevices() throws -> [HelperDevice]
    func scan(timeout: TimeInterval) throws -> [HelperDevice]
    func services(address: String, timeout: TimeInterval) throws -> [HelperService]
    /// Bonds with the device, answering the host side of the numeric comparison.
    ///
    /// Returns `true` when macOS already had the device paired, in which case nothing touched the
    /// radio. A PIN or passkey request cannot be answered without a person at this machine, so it
    /// fails instead of leaving the pairing hanging.
    func bond(address: String, timeout: TimeInterval) throws -> Bool

    /// Opens the RFCOMM channel and returns its MTU. `channel` skips SDP when supplied.
    ///
    /// Data that arrives before the call returns is buffered inside the backend. It is delivered
    /// only after `startStreaming`, which the engine calls after emitting the successful `open`
    /// result. A failed open discards that buffer.
    func open(address: String, serviceUUIDBytes: [UInt8], channel: UInt8?, timeout: TimeInterval) throws -> Int
    /// Starts event delivery and flushes bytes buffered while `open` ran.
    func startStreaming()
    /// Writes one command as negotiated-MTU fragments, completing after the last fragment.
    ///
    /// The completion may run synchronously (empty write, closed channel, immediate queue
    /// failure) or later from an IOBluetooth callback.
    func write(_ data: Data, timeout: TimeInterval, completion: @escaping (Result<Void, HelperBackendError>) -> Void)
    /// Closes the channel and aborts an in-flight write. Idempotent.
    func close()
}

/// Backend failures already reduced to the protocol's error vocabulary.
///
/// `docs/helper-protocol.md` has no code for "the remote closed the channel"; `closed` is an
/// internal signal that `HelperEngine` turns into a `closed` event instead of a `result`.
enum HelperBackendError: Error, Equatable {
    case permissionDenied
    case notFound
    case timeout
    case sdpFailed
    case openFailed
    case notOpen
    case busy
    case io
    case closed
    /// Pairing completed with a failure; the code is the IOReturn the OS reported.
    case pairingFailed(IOReturn)
    /// The watch wanted a PIN or passkey; the helper has no way to ask for one.
    case pairingNeedsPin

    var code: HelperErrorCode {
        switch self {
        case .permissionDenied: return .permissionDenied
        case .notFound: return .notFound
        case .timeout: return .timeout
        case .sdpFailed: return .sdpFailed
        case .openFailed: return .openFailed
        case .notOpen: return .notOpen
        case .busy: return .busy
        case .io, .closed: return .io
        case .pairingFailed, .pairingNeedsPin: return .pairingFailed
        }
    }

    /// Fixed messages only: never an address, device name or payload byte.
    var message: String {
        switch self {
        case .permissionDenied: return "Bluetooth permission was denied"
        case .notFound: return "No Bluetooth device object is available for that address"
        case .timeout: return "The Bluetooth operation timed out"
        case .sdpFailed: return "The service discovery query failed"
        case .openFailed: return "The RFCOMM channel could not be opened"
        case .notOpen: return "No channel is open"
        case .busy: return "A channel is already open"
        case .io: return "The Bluetooth operation failed"
        case .closed: return "The channel closed"
        case .pairingFailed(let code):
            // The IOReturn is a code, not an identifier: it is what makes a failed bond diagnosable.
            return String(
                format: "macOS Bluetooth pairing failed with IOReturn 0x%08x. Accept the confirmation on the watch; if it still fails, the watch may only accept one bonded device.",
                UInt32(bitPattern: code)
            )
        case .pairingNeedsPin:
            return "The watch asked for a PIN; this pairing mode is not supported"
        }
    }
}
