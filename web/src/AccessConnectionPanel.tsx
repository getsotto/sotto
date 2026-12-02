import { useEffect, useState } from "react";

import {
  disconnectAccessConnection,
  fetchAccessConnection,
  fetchAccessPilotEntry,
  startAccessConnection,
  type AccessConnectionStatus,
} from "./api";

export function AccessConnectionPanel({ orgId, deleting }: { orgId: string; deleting: boolean }) {
  const [status, setStatus] = useState<AccessConnectionStatus | null>(null);
  const [handoff, setHandoff] = useState<{ attemptId: string; url: string } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void fetchAccessConnection(orgId).then(
      (value) => {
        if (!cancelled) setStatus(value);
      },
      () => {
        if (!cancelled) setError("Could not load the Access connection. Try again.");
      },
    );
    return () => {
      cancelled = true;
    };
  }, [orgId]);

  async function change(action: "refresh" | "enable" | "rotate" | "disconnect") {
    setBusy(true);
    setError(null);
    try {
      if (action === "disconnect") {
        await disconnectAccessConnection(orgId);
        setHandoff(null);
      } else if (action === "enable" || action === "rotate") {
        setHandoff(await startAccessConnection(orgId, action));
      }
      const next = await fetchAccessConnection(orgId);
      setStatus(next);
      setHandoff((link) => next?.pending?.state === "issued" && next.pending.attempt_id === link?.attemptId
        ? link
        : null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not update the Access connection.");
    } finally {
      setBusy(false);
    }
  }

  if (status === null && error === null) return null;

  const connected = status !== null && status.connection !== "disconnected";
  const pending = status?.pending;
  return (
    <section>
      <h3>Sotto Access</h3>
      {status !== null && <p>
        {status.connection === "active" ? "Connected" : status.connection === "registration_changed"
          ? "Registration changed. Rotate the credential to reconnect." : "Disconnected"}
        {pending && (pending.state === "expired"
          ? ". Setup expired. Start again to continue." : ". Waiting for Access to confirm setup.")}
      </p>}
      {status?.pilot_admitted === false && <p>This organisation is outside the Sotto Access Cloud pilot.</p>}
      {status?.launch_url && !deleting && <p><a href={status.launch_url} rel="noreferrer">Open Sotto Access</a></p>}
      {handoff && status?.pilot_admitted !== false && !deleting &&
        <p><a href={handoff.url} rel="noreferrer">Continue in Access</a></p>}
      {error && <p role="alert">{error}</p>}
      <div className="row">
        {status !== null && status.pilot_admitted !== false && <button disabled={busy || deleting} onClick={() => void change(connected ? "rotate" : "enable")}>
          {pending ? "Restart setup" : connected ? "Rotate credential" : "Enable Access"}
        </button>}
        {(connected || pending) && <button disabled={busy} onClick={() => {
          if (window.confirm("Disconnect this organisation from Sotto Access?")) void change("disconnect");
        }}>Disconnect Access</button>}
        <button disabled={busy} onClick={() => void change("refresh")}>Refresh status</button>
      </div>
    </section>
  );
}


export function AccessPilotEntry({ orgId }: { orgId: string }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    void fetchAccessPilotEntry(orgId).then(
      (destination) => { if (!cancelled) setUrl(destination); },
      () => { if (!cancelled) setUrl(null); },
    );
    return () => { cancelled = true; };
  }, [orgId]);

  return url && <p><a href={url} rel="noreferrer">Open Sotto Access</a></p>;
}
