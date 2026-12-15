# Temporary environment access feasibility

## Decision

Use assisted removal with explicit overdue status. A deadline schedules a key
holder’s work. If the recipient still holds the grant at the deadline, report
removal as overdue until Sotto confirms the grant change. A lease that blocks
server-mediated access at a deadline would require a separate design, including
the handling of keys and values clients already hold.

## Existing grant and rotation behaviour

Sotto stores an encrypted environment key for each granted recipient. A rotation
replaces the grant set and requires the client to rewrap current and retained history
data keys. The server checks the environment revision under lock, so a concurrent
write can invalidate the client’s prepared rotation. The client must refresh before
retrying. The request must also cover every active machine token. Removing a machine
recipient requires handling that token separately.

| Situation | User-visible result |
| --- | --- |
| Deadline in the future | Removal scheduled. The grant still applies. |
| Deadline reached and no key holder available | Removal overdue. Current access remains available. |
| Rotation preparation or submission fails | Removal remains overdue. Retry after checking current grant state. |
| Sotto confirms the intended removal and rotation | The removed recipient can no longer obtain the new environment key through the removed grant. |
| An offline recipient retains plaintext, keys or ciphertext | Previously obtained material can remain accessible. Subsequent writes use the rotated key hierarchy. |
| Permanent grant | No deadline or status change. |

## Capability and confirmation

Clients may offer deadlines when the issuer advertises `assisted-removal-v1` in
the `capabilities` array from `GET /server/info`. Existing grants start as
permanent. An authorised key holder can opt in by setting a deadline.

Use the Sotto server clock and an absolute UTC deadline. At equality the grant is
overdue. Scope a deadline to the environment, recipient and grant generation so
a stale deadline cannot remove a subsequently issued grant. Renewal and removal
must compare the same deadline revision. If renewal wins, discard the stale
removal attempt. If removal wins, renewal requires a new grant. The existing
environment revision still guards the rotation against concurrent writes. A
cancelled grant is permanent with a null deadline and a newer revision. A null
revision identifies a grant with no previous deadline update.

A timed-out request or a stale revision is insufficient evidence of removal.
After an uncertain outcome, refresh the authoritative grant and rotation result
before reporting completion. Report confirmed removal only when Sotto confirms
the rotation removed the intended grant generation.

## Using grant deadlines

Sotto advertises `assisted-removal-v1` for compatible clients. In environment
sharing, an organisation owner or admin who holds the environment key can open
the grant deadline controls. Set or renew an end time, or clear the deadline
to make the grant permanent. An overdue deadline remains visible while the
grant is outstanding, even if Access is unavailable.

Use the overdue removal action while the environment is unlocked. Sotto
checks the grant generation and deadline revision and commits the key rotation
before reporting removal. If the operation conflicts, refresh sharing to see
whether a renewal or grant replacement has happened. If it times out, check
the current status before trying again.

Access can read the minimal status for a current member through the
organisation-scoped `grant-deadline-status` endpoint. Pass the tracked
`grant_generation` to recover confirmed removal after a replacement grant, and
match the generation in the response before resolving the obligation. The
endpoint does not expose key material or accept writes.

Organisation offboarding can still revoke a grant before its deadline through
the ordinary CLI member removal flow. Only a rotation with the expected grant
generation and deadline revision confirms an assisted removal.

## Deployment recovery

After the deadline migration applies, use a compatible forward server build
for recovery. An older image whose embedded migrations end before the deadline
migration cannot start against that database. Returning to that image requires
a compatible database recovery point and reconciliation of later writes.

A point-in-time restore can undo a rotation, erase a receipt and rewind grant
generations. Before reopening Access or resuming assisted removals after a
restore, discard prepared rotations and reconcile tracked deadlines and
confirmations against the recovered grants with an authorised key holder. Treat
confirmations from the abandoned database history as requiring fresh evidence,
even when generation numbers match. Rotate again if the intended removal is
outstanding. Journal replay for organisation purges does not reconcile grant
deadlines or removal receipts.

## Disposable verification

Run `python3 -B -m unittest discover -s scripts/tests -p test_temporary_access_contract.py -v`.
The fixture models the contract with an isolated clock and in-memory records.
It exercises state and conflict rules without mutating grants or contacting a
deployment. Use disposable PostgreSQL integration tests to verify the server transactions separately.
