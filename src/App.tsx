import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Boxes,
  CheckCircle2,
  Cloud,
  Database,
  Flame,
  FolderOpen,
  HardDrive,
  Loader2,
  Plus,
  RefreshCw,
  ScrollText,
  Search,
  Send,
  ServerOff,
  Trash2,
  Unplug,
  Upload,
} from "lucide-react";
import { AddStorageDialog } from "./components/AddStorageDialog";
import { FileBrowser } from "./components/FileBrowser";
import { LogDialog } from "./components/LogDialog";
import { MegaDialog } from "./components/MegaDialog";
import { MediaFireDialog } from "./components/MediaFireDialog";
import { OAuthDialog } from "./components/OAuthDialog";
import { SearchDialog } from "./components/SearchDialog";
import { StorageDialog } from "./components/StorageDialog";
import { TDriveDialog } from "./components/TDriveDialog";
import { TeraBoxDialog } from "./components/TeraBoxDialog";
import { api, describeError } from "./lib/api";
import type { Account, OAuthProvider, Provider, SearchHit, Status } from "./lib/types";
import { providerName } from "./lib/types";

type Toast = { kind: "ok" | "error"; text: string };

function iconFor(provider: Provider) {
  if (provider === "mediafire") return Flame;
  if (provider === "tdrive") return Send;
  if (provider === "mega" || provider === "terabox") return Database;
  if (provider === "s3") return Boxes;
  if (provider === "b2") return Flame;
  return Cloud;
}

function toneFor(provider: Provider) {
  if (provider === "mega" || provider === "terabox" || provider === "mediafire" || provider === "tdrive")
    return "amber";
  if (provider === "s3" || provider === "b2") return "slate";
  return "blue";
}

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [selected, setSelected] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [oauth, setOauth] = useState<OAuthProvider | null>(null);
  const [megaOpen, setMegaOpen] = useState(false);
  const [teraOpen, setTeraOpen] = useState(false);
  const [mfOpen, setMfOpen] = useState(false);
  const [tdriveOpen, setTdriveOpen] = useState(false);
  const [storage, setStorage] = useState<"s3" | "b2" | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [logAccount, setLogAccount] = useState<Account | null>(null);
  const [focus, setFocus] = useState<{ accountId: string; path: string; nonce: number } | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const toastTimer = useRef<number | undefined>(undefined);

  const notify = useCallback((kind: Toast["kind"], text: string) => {
    setToast({ kind, text });
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 4800);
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

  const accounts = status?.accounts ?? [];
  const letters = status?.letters ?? [];
  const active = accounts.find((account) => account.id === activeId) ?? null;

  useEffect(() => {
    if (!status) return;
    if (accounts.length === 0) {
      setActiveId(null);
      return;
    }
    if (!activeId || !accounts.some((account) => account.id === activeId)) {
      setActiveId(accounts[0].id);
    }
  }, [status, accounts, activeId]);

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

  const openDrive = (drive: string) => {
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
    setMfOpen(false);
    setTdriveOpen(false);
    setStorage(null);
    notify("ok", message);
  };

  const choose = (open: () => void) => {
    setAddOpen(false);
    open();
  };

  const showHit = (hit: SearchHit) => {
    setSearchOpen(false);
    setActiveId(hit.accountId);
    setFocus({
      accountId: hit.accountId,
      path: hit.path.includes("/") ? hit.path.slice(0, hit.path.lastIndexOf("/")) : "",
      nonce: Date.now(),
    });
  };

  const doRefresh = async () => {
    setRefreshing(true);
    await refresh();
    setRefreshing(false);
  };

  const runSearch = () => {
    if (accounts.length === 0) return;
    setSearchOpen(true);
  };

  return (
    <div className="app">
      <div className="aurora" aria-hidden="true" />

      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark">
            <HardDrive size={21} strokeWidth={1.9} />
          </span>
          <div className="brand-copy">
            <h1>LocalDrive</h1>
            <p>Your cloud, one dashboard.</p>
          </div>
        </div>

        <div className="side-section">
          <div className="side-label">
            <span>My drives</span>
            <span className="side-count">{accounts.length}</span>
          </div>
          <div className="drive-list">
            {accounts.length === 0 && <p className="side-empty">No drives connected yet.</p>}
            {accounts.map((account) => {
              const Icon = iconFor(account.provider);
              const isActive = account.id === activeId;
              return (
                <button
                  key={account.id}
                  type="button"
                  className={`drive-item${isActive ? " is-active" : ""}`}
                  onClick={() => setActiveId(account.id)}
                  title={account.label}
                >
                  <span className={`drive-icon tone-${toneFor(account.provider)}`}>
                    <Icon size={17} />
                  </span>
                  <span className="drive-copy">
                    <span className="drive-name">{account.label}</span>
                    <span className="drive-sub">
                      {account.mounted ? `Mounted ${account.mounted}:` : providerName(account.provider)}
                    </span>
                  </span>
                  <span
                    className={`drive-dot${account.mounted ? " on" : ""}`}
                    title={account.mounted ? `Mounted on ${account.mounted}:` : "Not mounted"}
                  />
                </button>
              );
            })}
          </div>
          <button type="button" className="add-drive" onClick={() => setAddOpen(true)}>
            <Plus size={16} /> Add storage
          </button>
        </div>

        <div className="side-foot">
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
            <RefreshCw size={16} className={refreshing ? "spin" : undefined} />
          </button>
        </div>
      </aside>

      <main className="workspace">
        <header className="workspace-top">
          <div className="search-box">
            <Search size={16} />
            <input
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") runSearch();
              }}
              placeholder="Search file names across every drive…"
              aria-label="Search across every drive"
            />
            <button
              type="button"
              className="btn btn-ghost search-go"
              onClick={runSearch}
              disabled={accounts.length === 0}
            >
              Search all
            </button>
          </div>
        </header>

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

            {!active ? (
              <section className="welcome">
                <p className="eyebrow">Cloud storage, as a local drive</p>
                <h2>Mount it. Or just use it right here.</h2>
                <p className="welcome-lead">
                  Connect Google Drive, Dropbox, OneDrive, Box, pCloud, Yandex Disk, MEGA, TeraBox,
                  MediaFire, T-Drive, any S3/R2 bucket, or Backblaze B2. Browse, upload and search
                  without mounting anything — or put the same account on a drive letter.
                </p>
                <button type="button" className="btn btn-primary big" onClick={() => setAddOpen(true)}>
                  <Plus size={17} /> Add your first storage
                </button>

                <div className="feature-grid">
                  <div className="feature">
                    <span className="feature-icon tone-blue">
                      <FolderOpen size={19} />
                    </span>
                    <strong>Dashboard, no mount needed</strong>
                    <p>Unmount the drive and your files stay reachable inside LocalDrive.</p>
                  </div>
                  <div className="feature">
                    <span className="feature-icon tone-amber">
                      <Upload size={19} />
                    </span>
                    <strong>Upload from the app</strong>
                    <p>Pick files and they go straight to the open folder in the cloud.</p>
                  </div>
                  <div className="feature">
                    <span className="feature-icon tone-slate">
                      <Search size={19} />
                    </span>
                    <strong>Search every account</strong>
                    <p>One file name, all drives — even providers without a search API.</p>
                  </div>
                </div>
              </section>
            ) : (
              <>
                <section className="drive-head">
                  <div className="drive-head-main">
                    <span className={`drive-avatar tone-${toneFor(active.provider)}`}>
                      {(() => {
                        const Icon = iconFor(active.provider);
                        return <Icon size={23} />;
                      })()}
                    </span>
                    <div className="drive-head-copy">
                      <h2>{active.label}</h2>
                      <p>
                        {providerName(active.provider)} ·{" "}
                        {active.mounted
                          ? `Mounted on ${active.mounted}: and readable here`
                          : "Browsing in-app — no drive letter needed"}
                      </p>
                    </div>
                  </div>

                  <div className="drive-actions">
                    {active.provider === "mediafire" || active.provider === "tdrive" ? (
                      <span
                        className="mount-note"
                        title={
                          active.provider === "tdrive"
                            ? "T-Drive keeps encrypted chunks in Telegram, so it stays inside the dashboard."
                            : "MediaFire has no WebDAV access, so it stays inside the dashboard."
                        }
                      >
                        Dashboard only — no drive letter
                      </span>
                    ) : active.mounted ? (
                      <>
                        <button
                          type="button"
                          className="btn btn-ghost"
                          onClick={() => openDrive(active.mounted!)}
                        >
                          <FolderOpen size={16} /> Open {active.mounted}:
                        </button>
                        <button
                          type="button"
                          className="btn btn-ghost danger"
                          onClick={() => unmount(active)}
                          disabled={busyId === active.id}
                        >
                          {busyId === active.id ? (
                            <Loader2 size={16} className="spin" />
                          ) : (
                            <Unplug size={16} />
                          )}
                          Unmount
                        </button>
                      </>
                    ) : (
                      <>
                        <label className="letter-select">
                          <span>Drive</span>
                          <select
                            value={letterFor(active)}
                            onChange={(event) =>
                              setSelected((current) => ({
                                ...current,
                                [active.id]: event.target.value,
                              }))
                            }
                            disabled={busyId === active.id || letters.length === 0}
                            aria-label={`Drive letter for ${active.label}`}
                          >
                            {letters.map((letter) => (
                              <option key={letter} value={letter}>
                                {letter}:
                              </option>
                            ))}
                          </select>
                        </label>
                        <button
                          type="button"
                          className="btn btn-primary"
                          onClick={() => mount(active)}
                          disabled={busyId === active.id || letters.length === 0}
                        >
                          {busyId === active.id ? (
                            <Loader2 size={16} className="spin" />
                          ) : (
                            <Cloud size={16} />
                          )}
                          Mount
                        </button>
                      </>
                    )}
                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => setLogAccount(active)}
                      aria-label={`Mount log for ${active.label}`}
                      title="Mount log"
                    >
                      <ScrollText size={16} />
                    </button>
                    <button
                      type="button"
                      className="icon-btn danger"
                      onClick={() => remove(active)}
                      disabled={busyId === active.id}
                      aria-label={`Remove ${active.label}`}
                      title="Remove account"
                    >
                      <Trash2 size={16} />
                    </button>
                  </div>
                </section>

                <FileBrowser
                  account={active}
                  focusPath={focus?.accountId === active.id ? focus.path : null}
                  focusNonce={focus?.accountId === active.id ? focus.nonce : 0}
                  onNotify={notify}
                />
              </>
            )}
          </>
        )}
      </main>

      <AddStorageDialog
        open={addOpen}
        onClose={() => setAddOpen(false)}
        onOAuth={(provider) => choose(() => setOauth(provider))}
        onMega={() => choose(() => setMegaOpen(true))}
        onTerabox={() => choose(() => setTeraOpen(true))}
        onMediaFire={() => choose(() => setMfOpen(true))}
        onTDrive={() => choose(() => setTdriveOpen(true))}
        onBucket={(mode) => choose(() => setStorage(mode))}
      />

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
      <MediaFireDialog
        open={mfOpen}
        defaultLabel={nextLabel("mediafire")}
        onClose={() => setMfOpen(false)}
        onDone={(next) => connected(next, "MediaFire connected")}
      />
      <TDriveDialog
        open={tdriveOpen}
        defaultLabel={nextLabel("tdrive")}
        onClose={() => setTdriveOpen(false)}
        onDone={(next) => connected(next, "T-Drive connected")}
      />
      <StorageDialog
        open={storage !== null}
        mode={storage ?? "s3"}
        defaultLabel={nextLabel(storage ?? "s3")}
        onClose={() => setStorage(null)}
        onDone={(next) => connected(next, `${storage === "b2" ? "B2" : "Object storage"} connected`)}
      />
      <SearchDialog
        open={searchOpen}
        initialQuery={searchQuery}
        onClose={() => setSearchOpen(false)}
        onOpenHit={showHit}
      />
      <LogDialog open={Boolean(logAccount)} account={logAccount} onClose={() => setLogAccount(null)} />

      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          {toast.kind === "ok" ? <CheckCircle2 size={17} /> : <AlertTriangle size={17} />}
          <span>{toast.text}</span>
        </div>
      )}
    </div>
  );
}
