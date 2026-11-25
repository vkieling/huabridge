import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, StartupStatus } from "../data/types";
import {
  linkLabel,
  shouldRunStartupCheck,
  startupConnectionLabel,
  startupNotice,
  startupSettingHint,
} from "./startup";

const LINK: ConnectionSnapshot = {
  phase: "disconnected",
  deviceId: "AA:BB:CC:DD:EE:FF",
  deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
  since: "2026-11-25T10:00:00+01:00",
  detail: "No Bluetooth link; the saved pairing stays available",
  batteryPercent: null,
  charging: false,
  pairing: "paired",
  lastSync: null,
};

function status(overrides: Partial<StartupStatus> = {}): StartupStatus {
  return {
    knownWatch: true,
    checkOnOpen: true,
    automaticCheck: true,
    phase: "ready",
    detail:
      "Ready; the watch answered one authenticated check and the Bluetooth link is closed. Cached screens stay available.",
    checkedAt: "2026-11-25T10:00:00+01:00",
    ...overrides,
  };
}

describe("startup link words", () => {
  it("says Ready after the check closed the link, never Connected", () => {
    const label = startupConnectionLabel(LINK, status());
    expect(label).toBe("Ready");
    expect(label).not.toContain("Connected");
    expect(linkLabel(LINK, status())).toBe("Ready");
  });

  it("does not call a manual sync's own failed phase Ready", () => {
    expect(startupConnectionLabel({ ...LINK, phase: "failed" }, status())).toBeNull();
    expect(linkLabel({ ...LINK, phase: "failed" }, status())).toBe("Session failed");
  });

  it("names the check and an unanswered watch without claiming a connection", () => {
    expect(startupConnectionLabel(LINK, status({ phase: "checking" }))).toBe("Checking watch");
    expect(startupConnectionLabel(LINK, status({ phase: "unreachable" }))).toBe(
      "Offline · watch not found",
    );
    expect(startupConnectionLabel(LINK, status({ phase: "failed" }))).toBe(
      "Offline · check failed",
    );
  });

  it("leaves a credential problem to the pairing words", () => {
    expect(startupConnectionLabel(LINK, status({ phase: "credentialRejected" }))).toBeNull();
    expect(startupConnectionLabel({ ...LINK, pairing: "attention" }, status({ phase: "credentialRejected" }))).toBe(
      null,
    );
  });
});

describe("startup automatic check", () => {
  const options = { demo: false, busy: false, link: LINK };

  it("runs only for an explicit verified ready watch", () => {
    expect(shouldRunStartupCheck(status(), options)).toBe(true);
    expect(shouldRunStartupCheck(status({ automaticCheck: false }), options)).toBe(false);
    expect(shouldRunStartupCheck(status({ checkOnOpen: false }), options)).toBe(false);
    expect(shouldRunStartupCheck(status({ phase: "unreachable" }), options)).toBe(false);
  });

  it("never runs in demo, during another operation or without a paired selection", () => {
    expect(shouldRunStartupCheck(status(), { ...options, demo: true })).toBe(false);
    expect(shouldRunStartupCheck(status(), { ...options, busy: true })).toBe(false);
    expect(shouldRunStartupCheck(status(), { ...options, link: null })).toBe(false);
    expect(
      shouldRunStartupCheck(status(), {
        ...options,
        link: { ...LINK, pairing: "unpaired" },
      }),
    ).toBe(false);
  });
});

describe("startup recovery", () => {
  it("offers only an explicit retry for an unanswered watch", () => {
    const notice = startupNotice(status({ phase: "unreachable" }), true);
    expect(notice?.action).toBe("retry");
    expect(notice?.message).toContain("Cached screens");
  });

  it("offers pairing for a missing or rejected credential", () => {
    expect(startupNotice(status({ phase: "credentialMissing" }), true)?.action).toBe("pair");
    expect(startupNotice(status({ phase: "credentialRejected" }), true)?.action).toBe("pair");
  });

  it("shows nothing for a ready, checking, off or unselected watch", () => {
    expect(startupNotice(status(), true)).toBeNull();
    expect(startupNotice(status({ phase: "checking" }), true)).toBeNull();
    expect(startupNotice(status({ phase: "off" }), true)).toBeNull();
    expect(startupNotice(status({ phase: "unreachable" }), false)).toBeNull();
  });

  it("explains the setting without promising a connection", () => {
    expect(startupSettingHint(status(), false)).toContain("never pairs");
    expect(startupSettingHint(status(), true)).toContain("Unavailable while demo data");
    expect(startupSettingHint(null, false)).toContain("Reading");
  });
});
