/**
 * The Huawei account section of App settings.
 *
 * The id is stored by the backend in `~/.config/huabridge/account.json`; this screen only ever
 * sees a last-four mask. The change dialog is URL state (`?account=change`), so a screenshot or a
 * deep link can open it without a click, and closing removes the parameter.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";

import { IconClose } from "../components/icons";
import { Panel, Pill } from "../components/ui";
import { dataSource, errorMessage } from "../data";
import type { AccountStatus } from "../data/types";
import { keys } from "../lib/keys";

/** The warning shown whenever a saved pairing was made with another id. */
export const ACCOUNT_CONFIRMATION =
  "Saved pairings were made with a different account ID; you will need to pair the watch again.";

/** The sentence under the current-account row. */
export function accountSummary(status: AccountStatus): string {
  switch (status.source) {
    case "app":
      return "Set in this app";
    case "environment":
      return "From HUABRIDGE_USER_ID in the environment";
    case "dotenv":
      return "From HUABRIDGE_USER_ID in a .env file";
    case "none":
      return "Not set";
  }
}

/** One short label for the status pill. */
export function accountSourceLabel(status: AccountStatus): string {
  switch (status.source) {
    case "app":
      return "App setting";
    case "environment":
      return "Environment";
    case "dotenv":
      return ".env";
    case "none":
      return "Not set";
  }
}

/** The warning is shown for a known affected pairing or after the backend asks to confirm. */
export function accountWarningVisible(status: AccountStatus, needsConfirmation: boolean): boolean {
  return status.pairingsAffected > 0 || needsConfirmation;
}

/**
 * The change dialog's body, outside the Radix wrapper so the copy and the disabled Save can be
 * reviewed without a browser.
 */
export function ChangeAccountBody({
  status,
  value,
  acknowledged,
  needConfirmation,
  pending,
  failure,
  onValueChange,
  onAcknowledgedChange,
  onConfirm,
  onCancel,
}: {
  status: AccountStatus;
  value: string;
  acknowledged: boolean;
  needConfirmation: boolean;
  pending: boolean;
  failure: string | null;
  onValueChange: (value: string) => void;
  onAcknowledgedChange: (checked: boolean) => void;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const warning = accountWarningVisible(status, needConfirmation);
  return (
    <div className="stack-sm">
      <p className="note-text" style={{ margin: 0 }}>
        The numeric user ID of the Huawei account the watch is bound to via Huawei Health.{" "}
        <Link to="/help/huawei-account">What is this?</Link>
      </p>

      <div>
        <label className="settings-field-label" htmlFor="account-id">
          Huawei account ID
        </label>
        <input
          id="account-id"
          className="input"
          type="text"
          inputMode="numeric"
          pattern="[0-9]*"
          autoComplete="off"
          spellCheck={false}
          value={value}
          onChange={(event) => onValueChange(event.target.value)}
          disabled={pending}
          aria-describedby="account-id-hint"
        />
        <p className="settings-field-hint" id="account-id-hint">
          1–64 digits. Stored locally in a private file and shown masked afterwards. It is never
          sent anywhere except to the watch.
        </p>
      </div>

      {warning ? (
        <div className="notice notice-warning" role="alert">
          <div>
            <strong>{ACCOUNT_CONFIRMATION}</strong>
          </div>
        </div>
      ) : null}

      {warning ? (
        <label className="checkline">
          <input
            type="checkbox"
            checked={acknowledged}
            onChange={(event) => onAcknowledgedChange(event.target.checked)}
            disabled={pending}
          />
          <span>I understand the saved pairing will need to be made again.</span>
        </label>
      ) : null}

      {failure ? (
        <p className="settings-field-hint neg" role="alert">
          {failure}
        </p>
      ) : null}

      <div className="inline" style={{ justifyContent: "flex-end" }}>
        <button type="button" className="btn" onClick={onCancel} disabled={pending}>
          Cancel
        </button>
        <button
          type="button"
          className="btn btn-primary"
          onClick={onConfirm}
          disabled={pending || (warning && !acknowledged)}
        >
          {pending ? "Saving…" : "Save account ID"}
        </button>
      </div>
    </div>
  );
}

/** The Radix dialog around `ChangeAccountBody`; Radix owns focus, Escape and the overlay. */
export function ChangeAccountDialog({
  open,
  status,
  value,
  acknowledged,
  needConfirmation,
  pending,
  failure,
  onValueChange,
  onAcknowledgedChange,
  onConfirm,
  onClose,
}: {
  open: boolean;
  status: AccountStatus;
  value: string;
  acknowledged: boolean;
  needConfirmation: boolean;
  pending: boolean;
  failure: string | null;
  onValueChange: (value: string) => void;
  onAcknowledgedChange: (checked: boolean) => void;
  onConfirm: () => void;
  onClose: () => void;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog"
          aria-labelledby="account-dialog-title"
          aria-describedby="account-dialog-sub"
        >
          <div className="dialog-head">
            <div>
              <h2 className="dialog-title" id="account-dialog-title">
                Change the Huawei account ID
              </h2>
              <p className="dialog-sub" id="account-dialog-sub">
                The current value is {status.masked ?? "not set"}.
              </p>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>
          <ChangeAccountBody
            status={status}
            value={value}
            acknowledged={acknowledged}
            needConfirmation={needConfirmation}
            pending={pending}
            failure={failure}
            onValueChange={onValueChange}
            onAcknowledgedChange={onAcknowledgedChange}
            onConfirm={onConfirm}
            onCancel={onClose}
          />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The App settings "Huawei account" panel. */
export default function AccountSettingsPanel() {
  const queryClient = useQueryClient();
  const [search, setSearch] = useSearchParams();
  const status = useQuery({ queryKey: keys.account, queryFn: () => dataSource.accountStatus() });
  const [draft, setDraft] = useState("");
  const [acknowledged, setAcknowledged] = useState(false);
  const [needsConfirmation, setNeedsConfirmation] = useState(false);
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const dialogOpen = search.get("account") === "change";

  function openDialog() {
    setDraft("");
    setAcknowledged(false);
    setNeedsConfirmation(false);
    setFailure(null);
    const next = new URLSearchParams(search);
    next.set("account", "change");
    setSearch(next, { replace: true });
  }

  function closeDialog() {
    setDraft("");
    setAcknowledged(false);
    setNeedsConfirmation(false);
    setFailure(null);
    if (search.has("account")) {
      const next = new URLSearchParams(search);
      next.delete("account");
      setSearch(next, { replace: true });
    }
  }

  async function save() {
    if (pending) return;
    setPending(true);
    setFailure(null);
    try {
      const next = await dataSource.setAccountId(draft.trim(), acknowledged);
      queryClient.setQueryData(keys.account, next);
      await queryClient.invalidateQueries({ queryKey: keys.devices });
      await queryClient.invalidateQueries({ queryKey: keys.connection });
      closeDialog();
    } catch (error) {
      const message = errorMessage(error);
      if (message.includes("Confirm the change to continue")) {
        setNeedsConfirmation(true);
      } else {
        setFailure(message);
      }
    } finally {
      setPending(false);
    }
  }

  async function removeAppValue() {
    if (pending) return;
    setPending(true);
    setFailure(null);
    try {
      const next = await dataSource.clearAccountId();
      queryClient.setQueryData(keys.account, next);
      await queryClient.invalidateQueries({ queryKey: keys.devices });
      await queryClient.invalidateQueries({ queryKey: keys.connection });
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setPending(false);
    }
  }

  const current = status.data;
  return (
    <Panel
      title="Huawei account"
      note="The numeric ID of the Huawei account the watch is bound to. Stored only on this Mac."
    >
      <div className="settings-panel settings-panel-flat">
        <div className="settings-field">
          <div>
            <div className="settings-field-label">Current account</div>
            <div className="settings-field-hint" id="account-current" aria-live="polite">
              {status.isPending
                ? "Reading the Huawei account…"
                : status.isError
                  ? errorMessage(status.error)
                  : `${accountSummary(status.data)}${status.data.masked ? ` · ${status.data.masked}` : ""}`}
            </div>
            {current && current.pairingsAffected > 0 ? (
              <div className="settings-field-hint" style={{ marginTop: 4 }}>
                {ACCOUNT_CONFIRMATION}
              </div>
            ) : null}
          </div>
          <Pill tone={current?.configured ? "accent" : "neutral"}>
            {current ? accountSourceLabel(current) : "Reading…"}
          </Pill>
        </div>

        <div className="inline">
          <button
            type="button"
            className="btn btn-sm"
            onClick={openDialog}
            disabled={pending || !current}
          >
            Change…
          </button>
          {current?.source === "app" ? (
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => void removeAppValue()}
              disabled={pending}
            >
              Remove app value
            </button>
          ) : null}
          <Link className="btn btn-sm btn-ghost" to="/help/huawei-account">
            What is this?
          </Link>
        </div>

        {failure && !dialogOpen ? (
          <p className="settings-field-hint neg" role="alert">
            {failure}
          </p>
        ) : null}
      </div>

      {current ? (
        <ChangeAccountDialog
          open={dialogOpen}
          status={current}
          value={draft}
          acknowledged={acknowledged}
          needConfirmation={needsConfirmation}
          pending={pending}
          failure={failure}
          onValueChange={setDraft}
          onAcknowledgedChange={setAcknowledged}
          onConfirm={() => void save()}
          onClose={closeDialog}
        />
      ) : null}
    </Panel>
  );
}
