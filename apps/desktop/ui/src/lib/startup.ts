/**
 * The words and one recovery action for startup restore.
 *
 * A successful startup check closes the RFCOMM link, so these labels deliberately say `Ready`,
 * never `Connected`. A failed check leaves the cached screens and the saved pairing alone; only an
 * explicit button retries or starts pairing.
 */

import type { ConnectionSnapshot, StartupStatus } from "../data/types";
import { connectionStatusLabel } from "./connection";

export type StartupAction = "retry" | "pair";

/** Whether this launch may run the one automatic check for the restored watch. */
export function shouldRunStartupCheck(
  status: StartupStatus | null | undefined,
  options: {
    demo: boolean;
    busy: boolean;
    link: ConnectionSnapshot | null | undefined;
  },
): boolean {
  if (!status || options.demo || options.busy) return false;
  if (!status.knownWatch || !status.checkOnOpen || !status.automaticCheck) return false;
  if (status.phase !== "ready") return false;
  const link = options.link;
  return Boolean(
    link?.deviceId && link.phase === "disconnected" && link.pairing === "paired",
  );
}

export interface StartupNoticeView {
  tone: "warning";
  title: string;
  message: string;
  action: StartupAction;
}

/** The link label for the startup status, or null when the ordinary pairing words are right. */
export function startupConnectionLabel(
  link: ConnectionSnapshot | null | undefined,
  startup: StartupStatus | null | undefined,
): string | null {
  if (!startup?.knownWatch || !link?.deviceId) return null;
  switch (startup.phase) {
    case "checking":
      return "Checking watch";
    case "unreachable":
      return "Offline · watch not found";
    case "failed":
      return "Offline · check failed";
    case "ready":
      // Only a closed, verified link is Ready. A manual sync's own phase or a pairing problem keeps
      // its own honest words.
      return link.phase === "disconnected" && link.pairing === "paired" ? "Ready" : null;
    case "credentialMissing":
    case "credentialRejected":
    case "off":
      return null;
  }
}

/** The link label with the startup restoration words when they add information. */
export function linkLabel(
  link: ConnectionSnapshot | null | undefined,
  startup: StartupStatus | null | undefined,
): string {
  return startupConnectionLabel(link, startup) ?? connectionStatusLabel(link);
}

/** The tooltip sentence for a startup state that needs its own explanation, else null. */
export function startupLinkDetail(
  link: ConnectionSnapshot | null | undefined,
  startup: StartupStatus | null | undefined,
): string | null {
  if (!startup?.knownWatch || !link?.deviceId) return null;
  switch (startup.phase) {
    case "checking":
    case "unreachable":
    case "failed":
    case "credentialMissing":
    case "credentialRejected":
      return startup.detail;
    case "ready":
      return startup.detail;
    case "off":
      return null;
  }
}

/** One notice under the top bar for a restore that needs an explicit recovery action. */
export function startupNotice(
  startup: StartupStatus | null | undefined,
  hasWatch: boolean,
): StartupNoticeView | null {
  if (!startup?.knownWatch || !hasWatch) return null;
  switch (startup.phase) {
    case "unreachable":
      return {
        tone: "warning",
        title: "Saved watch not found",
        message: startup.detail,
        action: "retry",
      };
    case "failed":
      return {
        tone: "warning",
        title: "Saved watch check failed",
        message: startup.detail,
        action: "retry",
      };
    case "credentialMissing":
      return {
        tone: "warning",
        title: "Saved watch needs a credential",
        message: startup.detail,
        action: "pair",
      };
    case "credentialRejected":
      return {
        tone: "warning",
        title: "Saved pairing needs attention",
        message: startup.detail,
        action: "pair",
      };
    case "off":
    case "ready":
    case "checking":
      return null;
  }
}

/** The App settings sentence under the startup switch. */
export function startupSettingHint(status: StartupStatus | null | undefined, demo: boolean): string {
  if (demo) {
    return "Unavailable while demo data is selected. The simulator never reads or writes the live startup setting.";
  }
  if (!status) return "Reading the remembered watch…";
  if (!status.knownWatch) {
    return "Available after a watch has completed a pairing on this Mac.";
  }
  return "One read-only authenticated check when HuaBridge opens. It is on by default for the first remembered watch; turn it off here. It never pairs, reads an area, keeps the Bluetooth link open or retries. The saved identity and cached screens are restored first.";
}
