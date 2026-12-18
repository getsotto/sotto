import { useEffect, useState } from "react";

import { fetchAccount, logout, me } from "./api";
import { startLogin } from "./login";
import { Shell } from "./Shell";
import { deriveMasterKey, verifyAccountKeys } from "./vault";
import { TeamPanel } from "./TeamPanel";
import type { VaultDestination } from "./vaultDestination";
import { VaultView } from "./VaultView";

type Phase =
  | { kind: "checking" }
  | { kind: "error"; message: string }
  | { kind: "loggedOut" }
  | { kind: "setupRequired"; userId: string; checking: boolean; error: string | null }
  | { kind: "locked"; userId: string; salt: Uint8Array; encPrivateKeys: Uint8Array }
  | { kind: "unlocked"; userId: string; master: Uint8Array; encPrivateKeys: Uint8Array };

export function VaultApp({ destination }: { destination?: VaultDestination } = {}) {
  const [phase, setPhase] = useState<Phase>({ kind: "checking" });

  useEffect(() => {
    void (async () => {
      try {
        const user = await me();
        if (user === null) {
          setPhase({ kind: "loggedOut" });
          return;
        }
        const account = await fetchAccount();
        if (account === null) {
          setPhase({ kind: "setupRequired", userId: user.userId, checking: false, error: null });
          return;
        }
        setPhase({ kind: "locked", userId: user.userId, salt: account.salt, encPrivateKeys: account.encPrivateKeys });
      } catch (e) {
        setPhase({ kind: "error", message: e instanceof Error ? e.message : String(e) });
      }
    })();
  }, []);

  function checkSetupAgain() {
    if (phase.kind !== "setupRequired") return;
    const { userId } = phase;
    setPhase({ kind: "setupRequired", userId, checking: true, error: null });
    void (async () => {
      try {
        const account = await fetchAccount();
        if (account === null) {
          setPhase({ kind: "setupRequired", userId, checking: false, error: "Account setup is not published yet." });
          return;
        }
        setPhase({ kind: "locked", userId, salt: account.salt, encPrivateKeys: account.encPrivateKeys });
      } catch (e) {
        setPhase({
          kind: "setupRequired",
          userId,
          checking: false,
          error: e instanceof Error ? e.message : String(e),
        });
      }
    })();
  }

  function doLogout() {
    void (async () => {
      try {
        await logout();
        setPhase({ kind: "loggedOut" });
      } catch (e) {
        // The server couldn't clear the session - don't pretend we're logged out.
        setPhase({ kind: "error", message: e instanceof Error ? e.message : String(e) });
      }
    })();
  }

  switch (phase.kind) {
    case "checking":
      return (
        <Shell>
          <p className="muted">Loading…</p>
        </Shell>
      );
    case "error":
      return (
        <Shell>
          <p role="alert">{phase.message}</p>
          <button className="primary" type="button" onClick={() => window.location.reload()}>
            Reload
          </button>
        </Shell>
      );
    case "setupRequired":
      return (
        <Shell onLogout={doLogout}>
          <h1>Finish setting up Sotto</h1>
          <p className="muted">
            Your GitHub session is active, but this account has not published its encrypted account bundle yet.
          </p>
          <p>On the device where you keep your Emergency Kit, run:</p>
          <pre><code>sotto init{"\n"}sotto login{"\n"}sotto push</code></pre>
          <p className="muted">If you already initialized Sotto, do not create another identity; log in and push the existing account.</p>
          <button className="primary" type="button" onClick={checkSetupAgain} disabled={phase.checking}>
            {phase.checking ? "Checking…" : "Check setup again"}
          </button>
          <p><a href="/cloud">Manage Cloud billing and recovery</a></p>
          {phase.error !== null && <p role="alert">{phase.error}</p>}
        </Shell>
      );
    case "loggedOut":
      return (
        <Shell>
          <h1>Log in to view your secrets in the browser.</h1>
          <p className="muted">
            The web client runs the same crypto core as the CLI, via WebAssembly. Your keys never
            leave this browser.
          </p>
          <button className="primary" onClick={() => startLogin(window.location.pathname)}>
            Log in with GitHub
          </button>
        </Shell>
      );
    case "locked":
      return (
        <UnlockForm
          salt={phase.salt}
          encPrivateKeys={phase.encPrivateKeys}
          onUnlock={(master) =>
            setPhase({ kind: "unlocked", userId: phase.userId, master, encPrivateKeys: phase.encPrivateKeys })
          }
          onLogout={doLogout}
        />
      );
    case "unlocked":
      if (destination?.kind === "members") {
        return (
          <Shell onLogout={doLogout}>
            <h1>Organisation members</h1>
            <TeamPanel master={phase.master} encPrivateKeys={phase.encPrivateKeys} linkedOrgId={destination.orgId} />
            <a href="/app">Back to vault</a>
          </Shell>
        );
      }
      return (
        <VaultView
          destination={destination}
          userId={phase.userId}
          master={phase.master}
          encPrivateKeys={phase.encPrivateKeys}
          onLogout={doLogout}
        />
      );
  }
}

function UnlockForm({
  salt,
  encPrivateKeys,
  onUnlock,
  onLogout,
}: {
  salt: Uint8Array;
  encPrivateKeys: Uint8Array;
  onUnlock: (master: Uint8Array) => void;
  onLogout: () => void;
}) {
  const [password, setPassword] = useState("");
  const [passwordVisible, setPasswordVisible] = useState(false);
  const [secretKey, setSecretKey] = useState("");
  const [secretKeyVisible, setSecretKeyVisible] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function unlock() {
    setBusy(true);
    setError(null);
    setPasswordVisible(false);
    setSecretKeyVisible(false);
    let master: Uint8Array | null = null;
    try {
      master = await deriveMasterKey(password, secretKey, salt);
      // Any password and secret key derive *some* key; only opening the account's sealed private
      // keys proves they were the right ones, so check that before showing the vault.
      verifyAccountKeys(master, encPrivateKeys);
      onUnlock(master);
    } catch {
      master?.fill(0);
      setError("Couldn't unlock - check your master password and secret key.");
      setBusy(false);
    }
  }

  return (
    <Shell onLogout={onLogout}>
      <h1>Unlock your vault</h1>
      <p className="muted">
        Your master password and secret key stay in this browser - the server never sees them.
      </p>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void unlock();
        }}
      >
        <div className="secret-key-field">
          <label htmlFor="unlock-master-password">Master password</label>
          <div className="secret-key-controls">
            <input
              id="unlock-master-password"
              className="master-password"
              type={passwordVisible ? "text" : "password"}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
            <button
              type="button"
              className="ghost sm"
              disabled={busy}
              onClick={() => setPasswordVisible((visible) => !visible)}
            >
              {passwordVisible ? "Hide master password" : "Show master password"}
            </button>
          </div>
        </div>
        <div className="secret-key-field">
          <label htmlFor="unlock-secret-key">Secret key (SK1-…)</label>
          <div className="secret-key-controls">
            <input
              id="unlock-secret-key"
              className="secret-key"
              type={secretKeyVisible ? "text" : "password"}
              value={secretKey}
              onChange={(e) => setSecretKey(e.target.value)}
              autoComplete="off"
            />
            <button
              type="button"
              className="ghost sm"
              disabled={busy}
              onClick={() => setSecretKeyVisible((visible) => !visible)}
            >
              {secretKeyVisible ? "Hide secret key" : "Show secret key"}
            </button>
          </div>
        </div>
        <button className="primary" type="submit" disabled={busy}>
          {busy ? "Deriving key…" : "Unlock"}
        </button>
      </form>
      {error !== null && <p role="alert">{error}</p>}
      <p><a href="/cloud">Manage Cloud billing and recovery</a></p>
    </Shell>
  );
}
