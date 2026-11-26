import { describe, expect, it } from "vitest";

import type { DeviceModel } from "../data/types";
import {
  EXPERIMENTAL_DETAIL,
  experimentalWarning,
  isExperimentalModel,
  modelSupport,
} from "./model-support";

const FIT4: DeviceModel = {
  id: "watch-fit-4",
  displayName: "HUAWEI WATCH FIT 4",
  verified: true,
  support: "verified",
  family: "harmonyFit",
  quirksInheritedFrom: null,
  deviceReadsMustBeEncrypted: true,
  transactionsEncrypted: true,
  uploadRateBytesPerSecond: 70 * 1024,
  connectionTimeLimitSeconds: null,
  watchfaceScreen: null,
};

const FIT3: DeviceModel = {
  ...FIT4,
  id: "huawei-watch-fit-3",
  displayName: "Huawei Watch Fit 3",
  verified: false,
  support: "experimental",
  quirksInheritedFrom: "watch-fit-4",
  uploadRateBytesPerSecond: null,
};

const UNVERIFIED: DeviceModel = {
  ...FIT4,
  id: "unverified",
  displayName: "HONOR MagicWatch 2-C0FF",
  verified: false,
  support: "unverified",
  family: "other",
  quirksInheritedFrom: null,
  deviceReadsMustBeEncrypted: false,
  transactionsEncrypted: false,
  uploadRateBytesPerSecond: null,
};

describe("model support", () => {
  it("reads the tier matrix from the snapshot", () => {
    expect(modelSupport(FIT4)).toBe("verified");
    expect(modelSupport(FIT3)).toBe("experimental");
    expect(modelSupport(UNVERIFIED)).toBe("unverified");
    expect(modelSupport(null)).toBe("unverified");
    expect(modelSupport(undefined)).toBe("unverified");
  });

  it("falls back to the legacy verified flag when support is absent", () => {
    const legacy = { ...FIT4, support: undefined };
    expect(modelSupport(legacy)).toBe("verified");
    expect(modelSupport({ ...UNVERIFIED, support: undefined })).toBe("unverified");
  });

  it("gates writes only for the experimental tier", () => {
    expect(isExperimentalModel(FIT4)).toBe(false);
    expect(isExperimentalModel(FIT3)).toBe(true);
    expect(isExperimentalModel(UNVERIFIED)).toBe(false);
  });

  it("uses the exact warning sentence and names the runbook", () => {
    expect(experimentalWarning("Huawei Watch Fit 3")).toBe(
      "Experimental support: Huawei Watch Fit 3 hasn't been tested with this app; it uses Watch Fit 4 behaviour. Continue?",
    );
    expect(EXPERIMENTAL_DETAIL).toContain("docs/devices/verification.md");
  });
});
