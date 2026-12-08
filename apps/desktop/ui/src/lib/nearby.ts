/**
 * What the Connect panel does with a watch's pairing state.
 *
 * The nearby search adds one state, `nearby`: a watch this computer has never paired. It must go
 * through the ordinary pair flow (whose first step bonds it over Bluetooth), never the settled
 * saved-pairing panel, even though the picker now knows its name.
 */

import type { PairingStatus } from "../data/types";

/** How the pair panel treats one listed watch. */
export type PairPanel = "settled" | "pair";

/**
 * `settled` is a watch with an accepted saved credential; `pair` is every other state, including a
 * watch the nearby search just found or one whose saved credential the watch rejected.
 */
export function pairPanelFor(pairing: PairingStatus): PairPanel {
  return pairing === "paired" ? "settled" : "pair";
}

/** True when the nearby search found this watch and this computer has not paired it. */
export function isNearbyWatch(pairing: PairingStatus): boolean {
  return pairing === "nearby";
}
