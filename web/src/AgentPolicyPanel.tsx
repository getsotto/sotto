import { useEffect, useId, useState } from "react";

import { fetchAgentPolicy, updateAgentPolicy, type AgentPolicy } from "./api";

export function AgentPolicyPanel({ orgId, canManage }: { orgId: string; canManage: boolean }) {
  const headingId = useId();
  const [policy, setPolicy] = useState<AgentPolicy | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [loadError, setLoadError] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    void fetchAgentPolicy(orgId).then(
      (next) => { if (current) setPolicy(next); },
      () => { if (current) setLoadError(true); },
    );
    return () => { current = false; };
  }, [orgId, loadAttempt]);

  async function save(delegationsEnabled: boolean) {
    if (!canManage || policy === null || saving) return;
    setSaving(true);
    setConfirming(false);
    setSaveError(null);
    try {
      const updated = await updateAgentPolicy(orgId, { delegationsEnabled, revision: policy.revision });
      setPolicy(updated);
      if (updated === null) {
        setSaveError("The agent policy changed or could not be updated. Review the current setting before trying again.");
        setLoadAttempt((attempt) => attempt + 1);
      }
    } catch (error) {
      setSaveError(error instanceof Error ? error.message : "Could not save the agent policy.");
      setPolicy(null);
      setLoadAttempt((attempt) => attempt + 1);
    } finally {
      setSaving(false);
    }
  }

  return (
    <section aria-labelledby={headingId}>
      <h3 id={headingId}>Agent policy</h3>
      <p className="muted">This setting affects only Access-backed broker delegations.</p>
      {saveError !== null && <p role="alert">{saveError}</p>}
      {loadError ? (
        <p>
          <span role="alert">Could not load the agent policy.</span>{" "}
          <button onClick={() => {
            setLoadError(false);
            setLoadAttempt((attempt) => attempt + 1);
          }}>Retry agent policy</button>
        </p>
      ) : policy === null ? (
        <p aria-live="polite">Loading agent policy…</p>
      ) : (
        <>
          <p aria-live="polite">
            {saving ? "Saving agent policy…" : policy.delegationsEnabled ? "Delegations enabled" : "Delegations paused"}
          </p>
          {canManage && (confirming ? (
            <div>
              <p>Pause Access-backed broker delegations for this organisation?</p>
              <button onClick={() => void save(false)}>Confirm pause</button>{" "}
              <button onClick={() => setConfirming(false)}>Cancel</button>
            </div>
          ) : policy.delegationsEnabled ? (
            <button disabled={saving} onClick={() => setConfirming(true)}>Pause delegations</button>
          ) : (
            <button disabled={saving} onClick={() => void save(true)}>Resume delegations</button>
          ))}
        </>
      )}
    </section>
  );
}
