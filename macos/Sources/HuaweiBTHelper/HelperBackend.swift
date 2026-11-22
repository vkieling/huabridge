import Foundation

/// The helper's Bluetooth surface. `HelperEngine` talks only to this protocol, so the NDJSON
/// codec and request dispatch can be tested with a fake backend and never touch IOBluetooth.
protocol BluetoothBackend: AnyObject {
    var isOpen: Bool { get }

    /// Radio-free diagnostics: only state macOS already holds for this process.
    func diagnose(address: String) -> [String: Any]
    func pairedDevices() throws -> [HelperDevice]
    func scan(timeout: TimeInterval) throws -> [HelperDevice]
    func services(address: String, timeout: TimeInterval) throws -> [HelperService]

    /// Opens the RFCOMM channel and returns its MTU. `channel` skips SDP when supplied.
    func open(address: String, serviceUUIDBytes: [UInt8], channel: UInt8?, timeout: TimeInterval) throws -> Int
    func write(_ data: Data, timeout: TimeInterval) throws
    /// Returns `nil` when no bytes arrived before `deadline`; throws `.closed` on a remote close.
    func read(until deadline: TimeInterval) throws -> Data?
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
        }
    }
}
