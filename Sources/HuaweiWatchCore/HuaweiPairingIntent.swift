import Foundation

public enum HuaweiPairingIntent: Equatable {
    case firstBind
    case reconnect
    /// Classic HiChain only: op 1 already issued an authToken (saved as pending) but the op-2
    /// bind was interrupted. Resume with op 2 using that token — Gadgetbridge's ordinary
    /// non-first connection — and promote only after its peer proofs verify. No PIN, no new op 1.
    case resumeBind
}
