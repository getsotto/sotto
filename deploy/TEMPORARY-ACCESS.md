# Temporary environment access feasibility

## Proposed assisted removal

A deadline would tell a key holder when to remove a recipient. After the deadline, an
outstanding grant would be overdue until Sotto confirms the grant change. A separate
lease could deny subsequent server-mediated access at a deadline. Its design would
need to account for key material and values that clients can already retain. Use
assisted removal for the first evaluation, pending agreement on this contract.

## Existing grant and rotation behaviour

Sotto stores an encrypted environment key for each granted recipient. A rotation
replaces the grant set and requires the client to rewrap current and retained history
data keys. The server checks the environment revision under lock, so a concurrent
write can invalidate the client’s prepared rotation. The client must refresh before
retrying. The request must also cover every active machine token. Removing a machine
recipient requires handling that token separately.

| Situation | Proposed user-visible result |
| --- | --- |
| Deadline in the future | Removal scheduled. The grant still applies. |
| Deadline reached and no key holder available | Removal overdue. Current access remains available. |
| Rotation preparation or submission fails | Removal remains overdue. Retry after checking current grant state. |
| Sotto confirms the intended removal and rotation | The removed recipient can no longer obtain the new environment key through the removed grant. |
| An offline recipient retains plaintext, keys or ciphertext | Previously obtained material can remain accessible. Subsequent writes use the rotated key hierarchy. |
| Permanent grant | No deadline or status change. |

Use the Sotto server clock and identify the target by environment and recipient.
A renewal and a removal must compare against the same deadline revision before
making the change. If renewal wins, discard the stale removal attempt. If removal
wins, renewal requires a new grant. A client with no deadline capability continues
to treat existing grants as permanent.
