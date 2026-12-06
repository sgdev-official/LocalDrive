import { useEffect, useState } from "react";
import { Database, Loader2, ShieldAlert } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface MegaDialogProps {
  open: boolean;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

export function MegaDialog({ open, defaultLabel, onClose, onDone }: MegaDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [user, setUser] = useState("");
  const [pass, setPass] = useState("");
  const [twofa, setTwofa] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setUser("");
    setPass("");
    setTwofa("");
    setError("");
    setBusy(false);
  }, [open, defaultLabel]);

  const submit = async () => {
    if (!user.trim() || !pass) {
      setError("Enter the MEGA email address and password.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const status = await api.addMega(user.trim(), pass, twofa.trim(), label.trim() || defaultLabel);
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open={open} title="Connect MEGA" onClose={busy ? () => undefined : onClose}>
      <div className="dialog-body">
        <p className="dialog-lead">
          MEGA has no browser sign-in for rclone, so it needs your account password. rclone obscures
          it in its config file; that is reversible, not encryption.
        </p>

        <label className="field">
          <span>Account name</span>
          <input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={defaultLabel}
            maxLength={40}
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>MEGA email</span>
          <input
            type="email"
            value={user}
            onChange={(event) => setUser(event.target.value)}
            placeholder="you@example.com"
            autoComplete="username"
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>MEGA password</span>
          <input
            type="password"
            value={pass}
            onChange={(event) => setPass(event.target.value)}
            autoComplete="current-password"
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>
            2FA code <em>only if enabled on the account</em>
          </span>
          <input
            value={twofa}
            onChange={(event) => setTwofa(event.target.value)}
            placeholder="6-digit code"
            inputMode="numeric"
            maxLength={12}
            disabled={busy}
          />
        </label>

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={busy}>
            {busy ? <Loader2 size={16} className="spin" /> : <Database size={16} />}
            {busy ? "Checking account…" : "Connect MEGA"}
          </button>
        </div>
      </div>
      <div className="dialog-foot">
        <ShieldAlert size={15} />
        <span>This password is sent only to the local rclone process on this PC.</span>
      </div>
    </Modal>
  );
}
