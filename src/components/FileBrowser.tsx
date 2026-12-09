import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowUp,
  ChevronRight,
  File as FileIcon,
  Folder,
  FolderOpen,
  FolderPlus,
  Loader2,
  RefreshCw,
  RotateCcw,
  Trash2,
  Upload,
  Wrench,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, describeError } from "../lib/api";
import type { Account, BrowseEntry } from "../lib/types";

interface FileBrowserProps {
  account: Account;
  focusPath: string | null;
  focusNonce: number;
  onNotify: (kind: "ok" | "error", text: string) => void;
}

function formatSize(size: number): string {
  if (size < 0) return "";
  if (size < 1024) return `${size} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = size / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[unit]}`;
}

function formatDate(value: string): string {
  if (!value) return "";
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleDateString();
}

export function FileBrowser({ account, focusPath, focusNonce, onNotify }: FileBrowserProps) {
  const [path, setPath] = useState("");
  const [entries, setEntries] = useState<BrowseEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [uploading, setUploading] = useState(false);
  const [folderBusy, setFolderBusy] = useState(false);
  const [rebuildBusy, setRebuildBusy] = useState(false);
  const [pruneBusy, setPruneBusy] = useState(false);
  const [error, setError] = useState("");
  const [busyPath, setBusyPath] = useState("");
  const request = useRef(0);
  const isTDrive = account.provider === "tdrive";

  const load = async (nextPath: string) => {
    const ticket = ++request.current;
    setLoading(true);
    setError("");
    try {
      const listing = await api.listDir(account.id, nextPath);
      if (ticket !== request.current) return;
      setPath(listing.path);
      setEntries(listing.entries);
    } catch (failure) {
      if (ticket !== request.current) return;
      setError(describeError(failure));
    } finally {
      if (ticket === request.current) setLoading(false);
    }
  };

  useEffect(() => {
    setPath("");
    setEntries([]);
    void load("");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account.id]);

  useEffect(() => {
    if (focusNonce > 0) void load(focusPath ?? "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusNonce]);

  const download = async (entry: BrowseEntry) => {
    setBusyPath(entry.path);
    setError("");
    try {
      await api.downloadFile(account.id, entry.path);
      onNotify("ok", `Downloaded and opened ${entry.name}`);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusyPath("");
    }
  };

  const upload = async () => {
    try {
      const picked = await open({
        multiple: true,
        title: `Upload to ${account.label}`,
        directory: false,
      });
      const files = picked === null ? [] : Array.isArray(picked) ? picked : [picked];
      if (files.length === 0) return;

      setUploading(true);
      setError("");
      const summary = await api.uploadFiles(account.id, path, files);
      await load(path);
      if (summary.failed.length > 0) {
        onNotify(
          "error",
          `Uploaded ${summary.uploaded}, ${summary.failed.length} failed: ${summary.failed
            .slice(0, 2)
            .join("; ")}`,
        );
      } else {
        onNotify("ok", `Uploaded ${summary.uploaded} file${summary.uploaded === 1 ? "" : "s"}`);
      }
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setUploading(false);
    }
  };

  const segments = path ? path.split("/") : [];

  const newFolder = async () => {
    const name = window.prompt("New folder name");
    if (!name || !name.trim()) return;
    setFolderBusy(true);
    setError("");
    try {
      const target = path ? `${path}/${name.trim()}` : name.trim();
      await api.createFolder(account.id, target);
      await load(path);
      onNotify("ok", `Created ${name.trim()}`);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setFolderBusy(false);
    }
  };

  const rebuild = async () => {
    setRebuildBusy(true);
    setError("");
    try {
      const count = await api.rebuildTDrive(account.id);
      await load(path);
      onNotify("ok", `Rebuilt the index from Telegram (${count} entries)`);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setRebuildBusy(false);
    }
  };

  const prune = async () => {
    setPruneBusy(true);
    setError("");
    try {
      const summary = await api.pruneTDrive(account.id);
      await load(path);
      onNotify(
        "ok",
        `Checked ${summary.checked} file${summary.checked === 1 ? "" : "s"}, removed ${summary.removed} ghost${summary.removed === 1 ? "" : "s"}`,
      );
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setPruneBusy(false);
    }
  };

  const removeEntry = async (entry: BrowseEntry) => {
    const what = entry.isDir ? "folder and everything inside it" : "file";
    if (!window.confirm(`Delete the ${what} “${entry.name}” from T-Drive and Telegram?`)) return;
    setBusyPath(entry.path);
    setError("");
    try {
      await api.deleteTDrive(account.id, entry.path);
      await load(path);
      onNotify("ok", `Deleted ${entry.name}`);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusyPath("");
    }
  };

  return (
    <section className="file-panel">
      <div className="file-toolbar">
        <button
          type="button"
          className="icon-btn subtle"
          onClick={() => void load(path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "")}
          disabled={loading || !path}
          aria-label="Up one folder"
        >
          <ArrowUp size={16} />
        </button>
        <div className="breadcrumbs">
          <button type="button" className="crumb" onClick={() => void load("")} disabled={loading}>
            <FolderOpen size={14} />
            {account.label}
          </button>
          {segments.map((segment, index) => {
            const target = segments.slice(0, index + 1).join("/");
            return (
              <span className="crumb-group" key={target}>
                <ChevronRight size={13} />
                <button
                  type="button"
                  className="crumb"
                  onClick={() => void load(target)}
                  disabled={loading}
                >
                  {segment}
                </button>
              </span>
            );
          })}
        </div>
        <button
          type="button"
          className="icon-btn subtle"
          onClick={() => void load(path)}
          disabled={loading}
          aria-label="Refresh folder"
        >
          <RefreshCw size={15} className={loading ? "spin" : undefined} />
        </button>
        {account.provider === "tdrive" && (
          <>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={() => void newFolder()}
              disabled={loading || folderBusy}
              title="New folder"
              aria-label="New folder"
            >
              {folderBusy ? <Loader2 size={15} className="spin" /> : <FolderPlus size={15} />}
            </button>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={() => void rebuild()}
              disabled={loading || rebuildBusy}
              title="Rebuild the index from the pinned Telegram manifest"
              aria-label="Rebuild T-Drive index"
            >
              {rebuildBusy ? <Loader2 size={15} className="spin" /> : <RotateCcw size={15} />}
            </button>
            <button
              type="button"
              className="icon-btn subtle"
              onClick={() => void prune()}
              disabled={loading || pruneBusy}
              title="Remove ghost files whose Telegram messages were deleted by hand"
              aria-label="Remove ghost files"
            >
              {pruneBusy ? <Loader2 size={15} className="spin" /> : <Wrench size={15} />}
            </button>
          </>
        )}
        <button
          type="button"
          className="btn btn-primary"
          onClick={() => void upload()}
          disabled={uploading || loading}
        >
          {uploading ? <Loader2 size={15} className="spin" /> : <Upload size={15} />}
          {uploading ? "Uploading…" : "Upload"}
        </button>
      </div>

      {error && <div className="inline-error file-error">{error}</div>}

      <div className="file-head-row">
        <span>Name</span>
        <span>Size</span>
        <span>Modified</span>
        <span />
      </div>

      <div className="file-list">
        {loading && entries.length === 0 && (
          <div className="browse-empty">
            <Loader2 size={18} className="spin" /> Loading folder…
          </div>
        )}
        {!loading && entries.length === 0 && !error && (
          <div className="browse-empty">This folder is empty. Use Upload to add files.</div>
        )}
        {entries.map((entry) =>
          entry.isDir ? (
            <div className="file-row is-folder" key={entry.path}>
              <button
                type="button"
                className="file-name row-open"
                onClick={() => void load(entry.path)}
              >
                <span className="file-icon folder">
                  <Folder size={17} />
                </span>
                <span className="file-label">{entry.name}</span>
              </button>
              <span className="file-meta">Folder</span>
              <span className="file-meta">{formatDate(entry.modified)}</span>
              <span className="file-action">
                {isTDrive && (
                  <button
                    type="button"
                    className="icon-btn subtle"
                    onClick={() => void removeEntry(entry)}
                    disabled={busyPath === entry.path}
                    title="Delete this folder from T-Drive"
                    aria-label={`Delete ${entry.name}`}
                  >
                    {busyPath === entry.path ? (
                      <Loader2 size={15} className="spin" />
                    ) : (
                      <Trash2 size={15} />
                    )}
                  </button>
                )}
              </span>
            </div>
          ) : (
            <div className="file-row" key={entry.path}>
              <span className="file-name" title={entry.path}>
                <span className="file-icon">
                  <FileIcon size={17} />
                </span>
                <span className="file-label">{entry.name}</span>
              </span>
              <span className="file-meta">{formatSize(entry.size)}</span>
              <span className="file-meta">{formatDate(entry.modified)}</span>
              <span className="file-action">
                <button
                  type="button"
                  className="btn btn-ghost"
                  onClick={() => void download(entry)}
                  disabled={busyPath === entry.path}
                >
                  {busyPath === entry.path ? (
                    <Loader2 size={14} className="spin" />
                  ) : (
                    <FileIcon size={14} />
                  )}
                  Open
                </button>
                {isTDrive && (
                  <button
                    type="button"
                    className="icon-btn subtle"
                    onClick={() => void removeEntry(entry)}
                    disabled={busyPath === entry.path}
                    title="Delete this file from T-Drive"
                    aria-label={`Delete ${entry.name}`}
                  >
                    <Trash2 size={14} />
                  </button>
                )}
              </span>
            </div>
          ),
        )}
      </div>
    </section>
  );
}
