import { useState } from "react";

import type { GrantDeadline } from "./api";

export function GrantDeadlineRow({ grant, busy, canRemove, onSave, onRemove }: {
  grant: GrantDeadline;
  busy: boolean;
  canRemove: boolean;
  onSave: (deadlineAt: string | null) => void;
  onRemove: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deadline, setDeadline] = useState(
    grant.deadlineAt === null ? "" : new Date(grant.deadlineAt).toISOString().slice(0, 16),
  );

  return (
    <li>
      <p>
        <strong>{grant.userId}</strong>{" "}
        {grant.status === "overdue" ? "Removal overdue" :
          grant.status === "scheduled" ? "Removal scheduled" : "Permanent access"}
        {grant.deadlineAt !== null && (
          <> · <time dateTime={grant.deadlineAt}>{new Date(grant.deadlineAt).toLocaleString()}</time></>
        )}
      </p>
      {editing ? (
        <form className="row" onSubmit={(event) => {
          event.preventDefault();
          if (deadline !== "") onSave(new Date(`${deadline}Z`).toISOString());
        }}>
          <label>
            Removal deadline (UTC) for {grant.userId}
            <input
              type="datetime-local"
              required
              value={deadline}
              onChange={(event) => setDeadline(event.target.value)}
              disabled={busy}
            />
          </label>
          <button type="submit" disabled={busy}>Save deadline</button>
          <button type="button" disabled={busy} onClick={() => setEditing(false)}>Close editor</button>
        </form>
      ) : (
        <button type="button" disabled={busy || confirming} onClick={() => setEditing(true)}>
          {grant.deadlineAt === null ? "Set deadline" : "Edit deadline"} for {grant.userId}
        </button>
      )}{" "}
      {grant.deadlineAt !== null && (
        <button type="button" disabled={busy || confirming} onClick={() => onSave(null)}>
          Cancel deadline for {grant.userId}
        </button>
      )}{" "}
      {canRemove && grant.status === "overdue" && grant.deadlineRevision !== null && (
        confirming ? (
          <div>
            <p>Rotate the environment key to remove {grant.userId}’s access to the new key.
              They may still have secrets they previously saved.</p>
            <button type="button" disabled={busy} onClick={() => {
              setConfirming(false);
              onRemove();
            }}>Confirm removal of {grant.userId}</button>{" "}
            <button type="button" disabled={busy} onClick={() => setConfirming(false)}>Keep access</button>
          </div>
        ) : (
          <button type="button" disabled={busy || editing} onClick={() => setConfirming(true)}>
            Remove access for {grant.userId}
          </button>
        )
      )}
    </li>
  );
}
