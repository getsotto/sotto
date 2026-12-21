import { useEffect, useState } from "react";
import { authoriseGrantInventory } from "./api";

const TOKEN_LIFETIME_MS = 10 * 60 * 1000;

export function GrantInventoryConfirmation({
  orgId, envId, campaignId,
}: { orgId: string; envId: string; campaignId: string }) {
  const [issued, setIssued] = useState<{ token: string; expiresAt: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    if (!issued) return;
    const clear = () => {
      setIssued(null);
      setNotice(null);
    };
    const timer = window.setTimeout(clear, Math.max(0, issued.expiresAt - Date.now()));
    window.addEventListener("pagehide", clear);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pagehide", clear);
    };
  }, [issued]);

  async function authorise() {
    setBusy(true);
    setError(null);
    setNotice(null);
    const expiresAt = Date.now() + TOKEN_LIFETIME_MS;
    try {
      const token = await authoriseGrantInventory(orgId, envId, campaignId);
      setIssued({ token, expiresAt });
      setNotice("Token ready to copy.");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not authorise grant inventory. Try again.");
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    if (!issued || issued.expiresAt <= Date.now()) {
      setIssued(null);
      setNotice(null);
      setError("The token expired. Authorise this campaign again.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await navigator.clipboard.writeText(issued.token);
      setNotice("Token copied. Paste it into the matching campaign in Sotto Access.");
    } catch {
      setError("Could not copy the token. Allow clipboard access for Sotto and try again.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <p>Allow Sotto Access to read grant inventory for this environment for up to 10 minutes.</p>
      <p>Campaign <code>{campaignId}</code></p>
      {issued ? (
        <button type="button" className="primary" disabled={busy} onClick={() => void copy()}>
          Copy inventory token
        </button>
      ) : (
        <button type="button" className="primary" disabled={busy} onClick={() => void authorise()}>
          {busy ? "Authorising…" : "Authorise this campaign"}
        </button>
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </>
  );
}
