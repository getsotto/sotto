import { useEffect, useRef, useState } from "react";

import { fetchShare, ShareUnavailable, type Share } from "./api";
import { urlSafeB64ToBytes } from "./base64";
import { Shell } from "./Shell";
import { loadWasm, share_open, share_passphrase_key } from "./wasm";

type State =
  | { kind: "idle" }
  | { kind: "revealing" }
  | { kind: "revealed"; bytes: Uint8Array; secret: string | null }
  | { kind: "error"; message: string };

// Returns null when the bytes are not valid UTF-8, so binary data is never shown or copied as text.
function decodeUtf8(bytes: Uint8Array): string | null {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}

function downloadBytes(bytes: Uint8Array) {
  const url = URL.createObjectURL(
    new Blob([new Uint8Array(bytes)], { type: "application/octet-stream" }),
  );
  const link = document.createElement("a");
  link.href = url;
  link.download = "sotto-secret.bin";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}

export function RecipientPage({ token }: { token: string }) {
  // Changing tokens creates a fresh session with no cached payload.
  return <RecipientSession key={token} token={token} />;
}

function RecipientSession({ token }: { token: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [passphrase, setPassphrase] = useState("");
  const [passphraseVisible, setPassphraseVisible] = useState(false);
  const [copyStatus, setCopyStatus] = useState<"idle" | "copying" | "copied" | "failed">("idle");
  const copyingRef = useRef(false);
  const revealedHeadingRef = useRef<HTMLHeadingElement>(null);
  const revealingRef = useRef(false);
  const shareRef = useRef<Share | null>(null);
  const activeRef = useRef(true);

  useEffect(() => {
    activeRef.current = true;

    return () => {
      activeRef.current = false;
      shareRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (state.kind === "revealed") {
      revealedHeadingRef.current?.focus();
    }
  }, [state.kind]);

  // Runs once per click. The fetch burns a view, so it must not run on mount or a prefetch.
  async function reveal() {
    if (!activeRef.current || revealingRef.current) {
      return;
    }

    revealingRef.current = true;
    setPassphraseVisible(false);
    setState({ kind: "revealing" });
    try {
      const fragment = window.location.hash.slice(1);
      if (fragment === "") {
        throw new Error("this link is missing its decryption key");
      }
      const fragmentKey = urlSafeB64ToBytes(fragment);

      await loadWasm();

      if (!activeRef.current) {
        return;
      }

      let share = shareRef.current;

      if (share === null) {
        share = await fetchShare(token);

        // Ignore a response belonging to an abandoned session.
        if (!activeRef.current) {
          return;
        }

        // Keep the payload even if validation or decryption fails.
        shareRef.current = share;
      }

      let aeadKey: Uint8Array;
      if (share.passphraseSalt !== null) {
        if (passphrase === "") {
          throw new Error("this link requires a passphrase");
        }
        aeadKey = share_passphrase_key(
          fragmentKey,
          new TextEncoder().encode(passphrase),
          share.passphraseSalt,
        );
      } else {
        aeadKey = fragmentKey;
      }

      const plaintext = share_open(aeadKey, share.encBlob);
      setState({ kind: "revealed", bytes: plaintext, secret: decodeUtf8(plaintext) });
    } catch (e) {
      if (!activeRef.current) {
        return;
      }
      const message =
        e instanceof ShareUnavailable
          ? e.message
          : `Couldn't reveal the secret: ${e instanceof Error ? e.message : String(e)}`;
      setState({ kind: "error", message });
    } finally {
      revealingRef.current = false;
    }
  }

  async function copySecret(secret: string) {
    if (copyingRef.current) {
      return;
    }
    copyingRef.current = true;
    setCopyStatus("copying");
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(secret);
      setCopyStatus("copied");
    } catch {
      setCopyStatus("failed");
    } finally {
      copyingRef.current = false;
    }
  }

  if (state.kind === "revealed" && state.secret !== null) {
    const secret = state.secret;
    return (
      <Shell>
        <h1 id="recipient-secret-heading" ref={revealedHeadingRef} tabIndex={-1}>
          Shared secret
        </h1>
        <p className="muted">
          This secret has now been viewed - copy it, it may not be available again.
        </p>
        <textarea
          aria-labelledby="recipient-secret-heading"
          className="secret-value"
          readOnly
          value={secret}
          rows={4}
          spellCheck={false}
        />
        <button
          className="primary"
          type="button"
          disabled={copyStatus === "copying"}
          onClick={() => void copySecret(secret)}
        >
          {copyStatus === "copying" ? "Copying…" : "Copy secret"}
        </button>
        {copyStatus === "copied" && <p role="status">Copied to clipboard.</p>}
        {copyStatus === "failed" && (
          <p role="alert">Copy failed. Select the secret above and copy it manually.</p>
        )}
      </Shell>
    );
  }

  if (state.kind === "revealed") {
    return (
      <Shell>
        <h1 id="recipient-secret-heading" ref={revealedHeadingRef} tabIndex={-1}>
          Shared secret
        </h1>
        <p className="muted">
          This secret has now been viewed. It is binary data rather than UTF-8 text, so it cannot
          be shown or copied as text. Save the original bytes instead - it may not be available
          again.
        </p>
        <button className="primary" type="button" onClick={() => downloadBytes(state.bytes)}>
          Download original bytes
        </button>
      </Shell>
    );
  }

  return (
    <Shell>
      <h1>You&rsquo;ve received a secret</h1>
      <p className="muted">
        It&rsquo;s end-to-end encrypted and may be one-time. Reveal it only when you&rsquo;re ready -
        opening it may consume the link.
      </p>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void reveal();
        }}
      >
        <div className="passphrase-field">
          <label htmlFor="recipient-passphrase">
            Passphrase (only if the sender set one)
          </label>
          <div className="passphrase-controls">
            <input
              id="recipient-passphrase"
              className="passphrase-input"
              type={passphraseVisible ? "text" : "password"}
              value={passphrase}
              onChange={(e) => setPassphrase(e.target.value)}
            />
            <button
              type="button"
              className="ghost sm"
              disabled={state.kind === "revealing"}
              onClick={() => setPassphraseVisible((visible) => !visible)}
            >
              {passphraseVisible ? "Hide passphrase" : "Show passphrase"}
            </button>
          </div>
        </div>
        <button className="primary" type="submit" disabled={state.kind === "revealing"}>
          {state.kind === "revealing" ? "Revealing…" : "Reveal secret"}
        </button>
      </form>
      {state.kind === "error" && <p role="alert">{state.message}</p>}
    </Shell>
  );
}
