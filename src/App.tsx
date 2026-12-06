import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Box,
  CheckCircle2,
  Cloud,
  Database,
  HardDrive,
  Loader2,
  Lock,
  RefreshCw,
  Search,
  ServerOff,
} from "lucide-react";
import { api, describeError } from "./lib/api";
import type { Account, OAuthProvider, Provider, SearchHit, Status } from "./lib/types";
import { providerName } from "./lib/types";
import { AccountCard } from "./components/AccountCard";
import { BrowseDialog } from "./components/BrowseDialog";
import { LogDialog } from "./components/LogDialog";
import { MegaDialog } from "./components/MegaDialog";
import { OAuthDialog } from "./components/OAuthDialog";
import { ProviderCard } from "./components/ProviderCard";
import { SearchDialog } from "./components/SearchDialog";
import { TeraBoxDialog } from "./components/TeraBoxDialog";

type Toast = { kind: "ok" | "error"; text: string };

const OAUTH_CARDS: Array<{
  provider: OAuthProvider;
  icon: typeof Cloud;
  tone: "blue" | "amber" | "slate";
  description: string;
  badge?: string;
}> = [
  {
    provider: "drive",
    icon: Cloud,
    tone: "blue",
    description: "Mount one or more Google accounts.",
    badge: "Multi-account",
  },
  { provider: "dropbox", icon: Box, tone: "blue", description: "Dropbox files on a drive letter." },
  { provider: "onedrive", icon: Cloud, tone: "blue", description: "Personal or work OneDrive." },
  { provider: "box", icon: Box, tone: "blue", description: "Box accounts through OAuth." },
  { provider: "pcloud", icon: Cloud, tone: "blue", description: "pCloud storage, OAuth sign-in." },
  {
    provider: "yandex",
    icon: HardDrive,
    tone: "blue",
    description: "Yandex Disk, OAuth sign-in.",
  },
];

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [selected, setSelected] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [oauth, setOauth] = useState<OAuthProvider | null>(null);
  const [megaOpen, setMegaOpen] = useState(false);
  const [teraOpen, setTeraOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [browseTarget, setBrowseTarget] = useState<{ accountId: string; path: string } | null>(null);
  const [logAccount, setLogAccount] = useState<Account | null>(null);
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
  const browseAccount = browseTarget
    ? accounts.find((account) => account.id === browseTarget.accountId) ?? null
    : null;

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

  const nextLabel = (provider: Provider) => {
    const used = accounts.filter((account) => account.provider === provider).length + 1;
    return `${providerName(provider)} ${used}`;
  };

  const connected = (next: Status, message: string) => {
    setStatus(next);
    setOauth(null);
    setMegaOpen(false);
    setTeraOpen(false);
    notify("ok", message);
  };

  const showHit = (hit: SearchHit) => {
    setSearchOpen(false);
    setBrowseTarget({
      accountId: hit.accountId,
      path: hit.path.includes("/") ? hit.path.slice(0, hit.path.lastIndexOf("/")) : "",
    });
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
          <button
            type="button"
            className="btn btn-ghost"
            onClick={() => setSearchOpen(true)}
            disabled={accounts.length === 0}
          >
            <Search size={16} /> Search all
          </button>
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
        <h2>Your cloud, on a drive letter — or right here.</h2>
        <p>
          Connect an account once, then mount it, browse it without mounting, or search every account
          at once. Mounts keep running after this window closes.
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
              <span className="muted">Eight connectors, as many accounts as you need.</span>
            </div>
            <div className="provider-grid">
              {OAUTH_CARDS.map((card) => (
                <ProviderCard
                  key={card.provider}
                  icon={card.icon}
                  tone={card.tone}
                  name={providerName(card.provider)}
                  description={card.description}
                  badge={card.badge}
                  onClick={() => setOauth(card.provider)}
                />
              ))}
              <ProviderCard
                icon={Lock}
                tone="amber"
                name="MEGA"
                description="Email, password and optional 2FA."
                onClick={() => setMegaOpen(true)}
              />
              <ProviderCard
                icon={Database}
                tone="amber"
                name="TeraBox"
                description="In-app sign-in, multiple accounts."
                badge="Multi-account"
                onClick={() => setTeraOpen(true)}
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
                    onBrowse={() => setBrowseTarget({ accountId: account.id, path: "" })}
                    onLogs={() => setLogAccount(account)}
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

      {oauth && (
        <OAuthDialog
          open
          provider={oauth}
          providerLabel={providerName(oauth)}
          defaultLabel={nextLabel(oauth)}
          onClose={() => setOauth(null)}
          onDone={(next) => connected(next, `${providerName(oauth)} connected`)}
        />
      )}
      <MegaDialog
        open={megaOpen}
        defaultLabel={nextLabel("mega")}
        onClose={() => setMegaOpen(false)}
        onDone={(next) => connected(next, "MEGA connected")}
      />
      <TeraBoxDialog
        open={teraOpen}
        defaultLabel={nextLabel("terabox")}
        onClose={() => setTeraOpen(false)}
        onDone={(next) => connected(next, "TeraBox connected")}
      />
      <BrowseDialog
        open={Boolean(browseTarget && browseAccount)}
        account={browseAccount}
        initialPath={browseTarget?.path ?? ""}
        onClose={() => setBrowseTarget(null)}
        onNotify={notify}
      />
      <SearchDialog open={searchOpen} onClose={() => setSearchOpen(false)} onOpenHit={showHit} />
      <LogDialog open={Boolean(logAccount)} account={logAccount} onClose={() => setLogAccount(null)} />

      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          {toast.kind === "ok" ? <CheckCircle2 size={17} /> : <AlertTriangle size={17} />}
          <span>{toast.text}</span>
        </div>
      )}
    </main>
  );
}
