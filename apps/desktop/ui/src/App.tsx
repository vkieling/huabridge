import { useState } from "react";

import { commands } from "./bindings";

/**
 * Placeholder start page. Lane W replaces it with the dashboard; for now it proves that the
 * webview reaches the Rust backend through the generated bindings.
 */
export default function App() {
  const [reply, setReply] = useState<string>("not asked yet");
  const [busy, setBusy] = useState(false);

  async function ask() {
    setBusy(true);
    try {
      const pong = await commands.ping();
      setReply(`${pong.ok ? "ok" : "failed"} (${pong.profile})`);
    } catch (error) {
      setReply(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="mx-auto flex min-h-screen max-w-2xl flex-col justify-center gap-6 p-8">
      <header className="space-y-2">
        <p className="text-xs font-semibold uppercase tracking-widest text-slate-500">
          Phase 0a skeleton
        </p>
        <h1 className="text-3xl font-semibold tracking-tight">Huawei Watch</h1>
        <p className="text-slate-600">
          The desktop shell is wired to the Rust backend. Data screens arrive in later lanes.
        </p>
      </header>
      <section className="rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
        <button
          type="button"
          onClick={ask}
          disabled={busy}
          className="rounded-lg bg-slate-900 px-4 py-2 text-sm font-medium text-white disabled:opacity-50"
        >
          {busy ? "Asking…" : "Ping the backend"}
        </button>
        <p className="mt-4 font-mono text-sm text-slate-700">{reply}</p>
      </section>
    </main>
  );
}
