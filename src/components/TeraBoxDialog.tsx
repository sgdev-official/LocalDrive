import { useEffect, useState } from "react";
import { Database, ExternalLink, Loader2 } from "lucide-react";
import { api, describeError } from "../lib/api";
import type { Status } from "../lib/types";
import { Modal } from "./Modal";

interface TeraBoxDialogProps {
  open: boolean;
  defaultLabel: string;
  onClose: () => void;
  onDone: (status: Status) => void;
}

type Phase = "intro" | "signin" | "working" | "error";

export function TeraBoxDialog({ open, defaultLabel, onClose, onDone }: TeraBoxDialogProps) {
  const [label, setLabel] = useState(defaultLabel);
  const [phase, setPhase] = useState<Phase>("intro");
  const [error, setError] = useState("");
  const [manual, setManual] = useState(false);
  const [cookie, setCookie] = useState("");
  const [opened, setOpened] = useState(false);
  const [manualBusy, setManualBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setLabel(defaultLabel);
    setPhase("intro");
    setError("");
    setManual(false);
    setCookie("");
    setOpened(false);
    setManualBusy(false);
  }, [open, defaultLabel]);

  const close = () => {
    if (opened) void api.closeTeraboxLogin().catch(() => undefined);
    onClose();
  };

  const openSignIn = async () => {
    setError("");
    try {
      await api.openTeraboxLogin();
      setOpened(true);
      setPhase("signin");
    } catch (failure) {
      setPhase("error");
      setError(describeError(failure));
    }
  };

  const connect = async () => {
    setPhase("working");
    setError("");
    try {
      const status = await api.connectTerabox(label.trim() || defaultLabel);
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
      setPhase("signin");
    }
  };

  const submitManual = async () => {
    if (!cookie.trim()) {
      setError("Paste your ndus cookie first.");
      return;
    }
    setManualBusy(true);
    setError("");
    try {
      const status = await api.addTerabox(cookie.trim(), label.trim() || defaultLabel);
      onDone(status);
    } catch (failure) {
      setError(describeError(failure));
    } finally {
      setManualBusy(false);
    }
  };

  const useDifferentAccount = async () => {
    setError("");
    try {
      await api.clearTeraboxSession();
      await api.openTeraboxLogin();
      setOpened(true);
      setPhase("signin");
    } catch (failure) {
      setPhase("error");
      setError(describeError(failure));
    }
  };

  return (
    <Modal open={open} title="Connect TeraBox" onClose={phase === "working" ? () => undefined : close}>
      <div className="dialog-body">
        <p className="dialog-lead">
          Sign in inside the TeraBox window, then press Connect. LocalDrive reads the session from its
          own window — never from Chrome — and never stores your password. Add the same provider again
          for each extra TeraBox account.
        </p>

        <label className="field">
          <span>Account name</span>
          <input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={defaultLabel}
            maxLength={40}
            disabled={phase === "working"}
          />
        </label>

        {phase === "signin" && (
          <div className="inline-note">
            The TeraBox window is open. Finish signing in there, then come back and press Connect.
          </div>
        )}

        {error && <div className="inline-error">{error}</div>}

        <div className="dialog-actions">
          {phase === "intro" && (
            <>
              <button type="button" className="btn btn-ghost" onClick={close}>
                Cancel
              </button>
              <button type="button" className="btn btn-primary" onClick={openSignIn}>
                <ExternalLink size={16} /> Open TeraBox sign-in
              </button>
            </>
          )}

          {phase === "signin" && (
            <>
              <button type="button" className="btn btn-ghost" onClick={openSignIn}>
                Reopen window
              </button>
              <button type="button" className="btn btn-primary" onClick={connect}>
                <Database size={16} /> Connect
              </button>
            </>
          )}

          {phase === "working" && (
            <span className="inline-working">
              <Loader2 size={16} className="spin" /> Reading session and checking access…
            </span>
          )}

          {phase === "error" && (
            <>
              <button type="button" className="btn btn-ghost" onClick={close}>
                Close
              </button>
              <button type="button" className="btn btn-primary" onClick={openSignIn}>
                Try again
              </button>
            </>
          )}
        </div>

        <button
          type="button"
          className="link-btn"
          onClick={() => {
            setManual((value) => !value);
            setError("");
          }}
        >
          {manual ? "Use the sign-in window instead" : "Trouble signing in? Paste a cookie instead"}
        </button>

        {!manual && (
          <button
            type="button"
            className="link-btn"
            onClick={useDifferentAccount}
            disabled={phase === "working"}
          >
            Adding another TeraBox account? Clear the saved session first
          </button>
        )}

        {manual && (
          <>
            <label className="field">
              <span>
                ndus cookie <em>or full cookie string</em>
              </span>
              <textarea
                value={cookie}
                onChange={(event) => setCookie(event.target.value)}
                placeholder="ndus=xxxxxxxxxxxxxxxx"
                rows={3}
                spellCheck={false}
                disabled={manualBusy}
              />
            </label>
            <div className="dialog-actions">
              <button type="button" className="btn btn-primary" onClick={submitManual} disabled={manualBusy}>
                {manualBusy ? <Loader2 size={16} className="spin" /> : <Database size={16} />}
                {manualBusy ? "Checking access…" : "Connect with cookie"}
              </button>
            </div>
          </>
        )}
      </div>
      <div className="dialog-foot">
        Only the session cookie is stored, on this PC. Your TeraBox password never reaches LocalDrive.
      </div>
    </Modal>
  );
}
