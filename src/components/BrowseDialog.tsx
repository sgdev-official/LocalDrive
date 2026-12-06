import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  ChevronRight,
  File as FileIcon,
  Folder,
  Loader2,
  RefreshCw,
} from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Account, BrowseEntry } from "../lib/types";
import { Modal } from "./Modal";

interface BrowseDialogProps {
  open: boolean;
  account: Account | null;
  initialPath: string;
  onClose: () => void;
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

export function BrowseDialog({
  open,
  account,
  initialPath,
  onClose,
  onNotify,
}: BrowseDialogProps) {
  const [path, setPath] = useState("");
  const [entries, setEntries] = useState<BrowseEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [busyPath, setBusyPath] = useState("");
  const request = useRef(0);

  const load = async (nextPath: string) => {
    if (!account) return;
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
    if (!open || !account) return;
    setEntries([]);
    setPath(initialPath);
    void load(initialPath);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, account?.id, initialPath]);

  const download = async (entry: BrowseEntry) => {
    if (!account) return;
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

  const segments = path ? path.split("/") : [];

  return (
    <Modal open={open} title={`Browse ${account?.label ?? "drive"}`} onClose={onClose} wide>
      <div className="browse-body">
        <div className="browse-toolbar">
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
              {account?.label ?? "Root"}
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
        </div>

        <p className="browse-note">
          This reads the cloud account directly through rclone — no drive letter or mount needed.
        </p>

        {error && <div className="inline-error">{error}</div>}

        <div className="browse-list">
          {loading && entries.length === 0 && (
            <div className="browse-empty">
              <Loader2 size={18} className="spin" /> Loading folder…
            </div>
          )}
          {!loading && entries.length === 0 && !error && (
            <div className="browse-empty">This folder is empty.</div>
          )}
          {entries.map((entry) =>
            entry.isDir ? (
              <button
                type="button"
                className="browse-row is-folder"
                key={entry.path}
                onClick={() => void load(entry.path)}
              >
                <Folder size={17} />
                <span className="browse-name">{entry.name}</span>
                <span className="browse-meta">Folder</span>
              </button>
            ) : (
              <div className="browse-row" key={entry.path}>
                <FileIcon size={17} />
                <span className="browse-name" title={entry.path}>
                  {entry.name}
                </span>
                <span className="browse-meta">{formatSize(entry.size)}</span>
                <button
                  type="button"
                  className="btn btn-ghost browse-action"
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
              </div>
            ),
          )}
        </div>
      </div>
      <div className="dialog-foot">
        Files are downloaded to Downloads\LocalDrive, then opened in their default app.
      </div>
    </Modal>
  );
}
