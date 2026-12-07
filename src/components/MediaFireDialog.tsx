import { useEffect, useState } from "react";
import { Flame, Loader2, ShieldCheck } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface MediaFireDialogProps {
  open: boolean;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

export function MediaFireDialog({ open, defaultLabel, onClose, onDone }: MediaFireDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [email, setEmail] = useState("");
  const [pass, setPass] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setEmail("");
    setPass("");
    setError("");
    setBusy(false);
  }, [open, defaultLabel]);

  const submit = async () => {
    if (!email.trim() || !pass) {
      setError("Enter the MediaFire email address and password.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const status = await api.addMediafire(
        email.trim(),
        pass,
        label.trim() || defaultLabel,
      );
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open={open} title="Connect MediaFire" onClose={busy ? () => undefined : onClose}>
      <div className="dialog-body">
        <p className="dialog-lead">
          MediaFire connects through its own API. Browse, upload, download and search its files in
          this dashboard. MediaFire has no WebDAV access, so it stays dashboard-only — no drive
          letter.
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
          <span>MediaFire email</span>
          <input
            type="email"
            value={email}
            onChange={(event) => setEmail(event.target.value)}
            placeholder="you@example.com"
            autoComplete="username"
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>MediaFire password</span>
          <input
            type="password"
            value={pass}
            onChange={(event) => setPass(event.target.value)}
            autoComplete="current-password"
            disabled={busy}
          />
        </label>

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={busy}>
            {busy ? <Loader2 size={16} className="spin" /> : <Flame size={16} />}
            {busy ? "Checking account…" : "Connect MediaFire"}
          </button>
        </div>
      </div>
      <div className="dialog-foot">
        <ShieldCheck size={15} />
        <span>Only MediaFire's session token is saved on this PC. The password is not stored.</span>
      </div>
    </Modal>
  );
}
