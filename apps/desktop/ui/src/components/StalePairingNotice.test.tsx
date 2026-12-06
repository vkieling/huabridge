import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import {
  STALE_PAIRING_MESSAGE,
  isStalePairingMessage,
} from "../lib/stale-pairing";
import { StalePairingNotice } from "./StalePairingNotice";

/** The session text the desktop receives for `ConnectError::StoredCredentialRejected`. */
const STORED_CREDENTIAL_REJECTED =
  "The watch session failed: The watch no longer accepts this computer's stored pairing (it was probably reset, or Huawei Health on your phone reconnected). Run `huabridge-cli pair --confirm-same-account-pair`; it backs up the old record and pairs again.";

describe("StalePairingNotice", () => {
  it("shows the plain sentence and opens Connect to pair again", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <StalePairingNotice />
      </MemoryRouter>,
    );

    expect(markup.replace(/&#x27;/g, "'")).toContain(STALE_PAIRING_MESSAGE);
    expect(markup).toContain("Pair again");
    expect(markup).toContain('href="/connect?repair=1"');
    // The technical CLI guidance stays out of the screen.
    expect(markup).not.toContain("huabridge-cli pair");
    // The rejection is the evidence; the app cannot prove Huawei Health caused it.
    expect(STALE_PAIRING_MESSAGE).not.toContain("This happens when");
    expect(STALE_PAIRING_MESSAGE).not.toContain("Huawei Health");
  });

  it("recognises a sync's or upload's stored-credential rejection", () => {
    expect(isStalePairingMessage(STORED_CREDENTIAL_REJECTED)).toBe(true);
    expect(
      isStalePairingMessage(
        "The music upload failed: the upload could not open connection: The watch no longer accepts this computer's stored pairing (it was probably reset, or Huawei Health on your phone reconnected).",
      ),
    ).toBe(true);
  });

  it("leaves every other failure alone", () => {
    expect(isStalePairingMessage("The music upload failed: the watch ended the upload.")).toBe(
      false,
    );
    expect(isStalePairingMessage("Timeout waiting for 28/05 on connection 1 of 1.")).toBe(false);
    expect(isStalePairingMessage(null)).toBe(false);
    expect(isStalePairingMessage(undefined)).toBe(false);
  });
});
