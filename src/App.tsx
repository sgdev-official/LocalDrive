import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Cloud,
  Database,
  HardDrive,
  Loader2,
  RefreshCw,
  ServerOff,
  ShieldAlert,
} from "lucide-react";
import { api, describeError } from "./lib/api";
import type { Account, Status } from "./lib/types";
import { AccountCard } from "./components/AccountCard";
import { GoogleDialog } from "./components/GoogleDialog";
import { ProviderCard } from "./components/ProviderCard";
import { TeraBoxDialog } from "./components/TeraBoxDialog";

type Toast = { kind: "ok" | "error"; text: string };

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [selected, setSelected] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [googleOpen, setGoogleOpen] = useState(false);
  const [teraOpen, setTeraOpen] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const toastTimer = useRef<number | undefined>(undefined);

  const notify = useCallback((kind: Toast["kind"], text: string) => {
    setToast({ kind, text });
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 4500);
  }, []);

  useEffect(() => () => window.clearTimeout(toastTimer.current), []);

  const refresh = useCallback(
    async (quiet = false) => {
      try {
        setStatus(await api.status());
      } catch (error) {
        if (!quiet) notify("error", describeError(error));
      }
    },
    [notify],
  );

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const id = window.setInterval(() => void refresh(true), 5000);
    return () => window.clearInterval(id);
  }, [refresh]);

  const run = async (id: string, action: () => Promise<Status>, success: string) => {
    setBusyId(id);
    try {
      setStatus(await action());
      notify("ok", success);
    } catch (error) {
      notify("error", describeError(error));
    } finally {
      setBusyId(null);
    }
  };

  const accounts = status?.accounts ?? [];
  const letters = status?.letters ?? [];
  const mountedCount = accounts.filter((account) => account.mounted).length;

  const letterFor = (account: Account) =>
    selected[account.id] ?? account.mounted ?? letters[0] ?? "";

  const mount = (account: Account) => {
    const letter = letterFor(account);
    if (!letter) return;
    void run(account.id, () => api.mount(account.id, letter), `${account.label} mounted on ${letter}:`);
  };

  const unmount = (account: Account) => {
    void run(account.id, () => api.unmount(account.id), `${account.label} unmounted`);
  };

  const remove = (account: Account) => {
    if (!window.confirm(`Remove “${account.label}” from LocalDrive? The cloud files are not touched.`)) {
      return;
    }
    void run(account.id, () => api.removeAccount(account.id), `${account.label} removed`);
  };

  const open = (drive: string) => {
    void api.openDrive(drive).catch((error) => notify("error", describeError(error)));
  };

  const nextLabel = (provider: "drive" | "terabox") => {
    const name = provider === "drive" ? "Google Drive" : "TeraBox";
    const used = accounts.filter((account) => account.provider === provider).length + 1;
    return `${name} ${used}`;
  };

  const connected = (next: Status, message: string) => {
    setStatus(next);
    setGoogleOpen(false);
    setTeraOpen(false);
    notify("ok", message);
  };

  const doRefresh = async () => {
    setRefreshing(true);
    await refresh();
    setRefreshing(false);
  };

  return (
    <main className="shell">
      <div className="aurora" aria-hidden="true" />

      <header className="topbar">
        <div className="brand">
          <span className="brand-mark">
            <HardDrive size={21} strokeWidth={1.9} />
          </span>
          <div className="brand-copy">
            <h1>LocalDrive</h1>
            <p>Cloud storage, as a local drive.</p>
          </div>
        </div>

        <div className="topbar-right">
          <span
            className={`engine-pill ${status?.engine ? "ok" : "missing"}`}
            title={status?.engine ?? "rclone engine not found"}
          >
            <span className="dot" />
            {status?.engine ? "Engine ready" : "Engine missing"}
          </span>
          <button
            type="button"
            className="icon-btn"
            onClick={doRefresh}
            aria-label="Refresh"
            disabled={refreshing}
          >
            <RefreshCw size={17} className={refreshing ? "spin" : undefined} />
          </button>
        </div>
      </header>

      <section className="hero">
        <h2>Your cloud, on a drive letter.</h2>
        <p>
          Connect an account once. LocalDrive mounts it as a normal Windows drive that keeps running
          after this window closes.
        </p>
      </section>

      {!status ? (
        <div className="loading-screen">
          <Loader2 size={22} className="spin" />
          <span>Starting LocalDrive…</span>
        </div>
      ) : (
        <>
          {!status.engine && (
            <div className="notice error">
              <ServerOff size={19} />
              <div>
                <strong>rclone engine not found</strong>
                <p>
                  Run <code>npm run fetch:engine</code>, or place <code>rclone.exe</code> next to the
                  app. Then reopen LocalDrive.
                </p>
              </div>
            </div>
          )}

          <section className="block">
            <div className="block-head">
              <h3>Add storage</h3>
              <span className="muted">Two providers, as many accounts as you need.</span>
            </div>
            <div className="provider-grid">
              <ProviderCard
                icon={Cloud}
                tone="blue"
                name="Google Drive"
                description="Mount one or more Google accounts."
                badge="Multi-account"
                onClick={() => setGoogleOpen(true)}
              />
              <ProviderCard
                icon={Database}
                tone="amber"
                name="TeraBox"
                description="Community connector via an ndus cookie."
                onClick={() => setTeraOpen(true)}
              />
              <ProviderCard
                icon={ShieldAlert}
                tone="slate"
                name="Jio Cloud"
                description="Unavailable — Jio exposes no public API."
                badge="No API"
                disabled
              />
            </div>
          </section>

          <section className="block">
            <div className="block-head">
              <h3>Connected accounts</h3>
              <span className="muted">
                {accounts.length} account{accounts.length === 1 ? "" : "s"} · {mountedCount} mounted
              </span>
            </div>

            {accounts.length === 0 ? (
              <div className="empty">
                <span className="empty-icon">
                  <HardDrive size={24} strokeWidth={1.7} />
                </span>
                <div>
                  <strong>No accounts yet</strong>
                  <p>Pick a provider above to add your first drive.</p>
                </div>
              </div>
            ) : (
              <div className="account-list">
                {accounts.map((account) => (
                  <AccountCard
                    key={account.id}
                    account={account}
                    letters={letters}
                    selectedLetter={letterFor(account)}
                    busy={busyId === account.id}
                    onSelectLetter={(letter) =>
                      setSelected((current) => ({ ...current, [account.id]: letter }))
                    }
                    onMount={() => mount(account)}
                    onUnmount={() => unmount(account)}
                    onOpen={() => account.mounted && open(account.mounted)}
                    onRemove={() => remove(account)}
                  />
                ))}
              </div>
            )}
          </section>

          <footer className="foot-note">
            <p>
              Mounts run as detached rclone processes, so they survive closing this window. Reopen
              LocalDrive any time to check or unmount them.
            </p>
            <p>Requires WinFsp · Windows 10/11 x64</p>
          </footer>
        </>
      )}

      <GoogleDialog
        open={googleOpen}
        defaultLabel={nextLabel("drive")}
        onClose={() => setGoogleOpen(false)}
        onDone={(next) => connected(next, "Google Drive connected")}
      />
      <TeraBoxDialog
        open={teraOpen}
        defaultLabel={nextLabel("terabox")}
        onClose={() => setTeraOpen(false)}
        onDone={(next) => connected(next, "TeraBox connected")}
      />

      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          {toast.kind === "ok" ? <CheckCircle2 size={17} /> : <AlertTriangle size={17} />}
          <span>{toast.text}</span>
        </div>
      )}
    </main>
  );
}
