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

The proposed version 1 capability, `assisted-removal-v1`, must be explicitly
advertised by Sotto before a client can offer a deadline. An issuer without the
capability keeps existing grants permanent. No deadline or automatic removal is
introduced for existing grants.

Use the Sotto server clock and an absolute UTC deadline. At equality the grant is
overdue. Scope a deadline to the environment, recipient and grant generation so
a stale deadline cannot remove a subsequently issued grant. Renewal and removal
must compare the same deadline revision. If renewal wins, discard the stale
removal attempt. If removal wins, renewal requires a new grant. The existing
environment revision still guards the rotation against concurrent writes.

A timed-out request or a stale revision is insufficient evidence of removal.
After an uncertain outcome, refresh the authoritative grant and rotation result
before reporting completion. Report confirmed removal only when Sotto confirms
the rotation removed the intended grant generation.

## Disposable verification

Run `python3 -B -m unittest discover -s scripts/tests -p test_temporary_access_contract.py -v`.
The fixture models the contract with an isolated clock and in-memory records.
It exercises state and conflict rules without mutating grants or contacting a
deployment. Server and client implementation belong to the subsequent PRs.
