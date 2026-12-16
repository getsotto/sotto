"""Disposable in-memory model of the temporary access contract."""

import unittest
from dataclasses import dataclass, replace


@dataclass(frozen=True)
class Grant:
    deadline: int | None = 10
    revision: int = 0
    generation: int = 0
    members: frozenset[str] = frozenset({"holder", "recipient"})


class AccessModel:
    def __init__(self, *, deadline=10, issuer_supported=True):
        self.grant = Grant(deadline=deadline)
        self.server_now = 0
        self.issuer_supported = issuer_supported
        self.writes = []

    @property
    def status(self):
        if "recipient" not in self.grant.members:
            return "completed"
        if self.grant.deadline is None:
            return "permanent"
        if self.server_now >= self.grant.deadline:
            return "overdue"
        return "scheduled"

    def _write(self, **changes):
        self.grant = replace(self.grant, revision=self.grant.revision + 1, **changes)
        self.writes.append(self.grant)

    def _is_current(self, expected):
        return self.issuer_supported and (
            expected.revision, expected.generation
        ) == (self.grant.revision, self.grant.generation)

    def renew(self, expected, deadline):
        if self._is_current(expected) and self.status in {"scheduled", "overdue"}:
            self._write(deadline=deadline)

    def remove(self, expected, *, holder, succeeded, verified, members):
        remaining = self.grant.members - {"recipient"}
        if (
            self._is_current(expected)
            and self.status == "overdue"
            and holder in remaining
            and succeeded
            and verified
            and members == remaining
        ):
            self._write(generation=self.grant.generation + 1, members=members)


class TemporaryAccessContractTest(unittest.TestCase):
    def setUp(self):
        self.model = AccessModel()
        self.original = self.model.grant

    def remove(self, expected, **overrides):
        result = dict(
            holder="holder", succeeded=True, verified=True,
            members=frozenset({"holder"}),
        )
        self.model.remove(expected, **(result | overrides))

    def assert_state(self, status, grant, writes):
        self.assertEqual(self.model.status, status)
        self.assertEqual(self.model.grant, grant)
        self.assertEqual(self.model.writes, writes)

    def test_server_deadline_and_offline_recipient(self):
        self.model.server_now = 9
        self.remove(self.original)
        self.assert_state("scheduled", self.original, [])

        self.model.server_now = 10
        self.assert_state("overdue", self.original, [])
        # The holder can rotate while the recipient is offline.
        self.remove(self.original)
        removed = Grant(revision=1, generation=1, members=frozenset({"holder"}))
        self.assert_state("completed", removed, [removed])

    def test_incomplete_rotations_leave_grant_overdue(self):
        self.model.server_now = 11
        for overrides in (
            dict(holder=None),
            dict(succeeded=False),
            dict(verified=False),
            dict(members=self.original.members),
        ):
            with self.subTest(**overrides):
                self.remove(self.original, **overrides)
                self.assert_state("overdue", self.original, [])

    def test_renewal_wins_against_removal_at_same_revision(self):
        self.model.server_now = 10
        self.model.renew(self.original, 20)
        renewed = Grant(deadline=20, revision=1)
        self.remove(self.original)
        self.assert_state("scheduled", renewed, [renewed])

        # Crossing the new deadline does not make the old operation current.
        self.model.server_now = 20
        self.remove(self.original)
        self.model.renew(self.original, 30)
        self.assert_state("overdue", renewed, [renewed])
        self.remove(renewed)
        removed = replace(renewed, revision=2, generation=1, members=frozenset({"holder"}))
        self.assert_state("completed", removed, [renewed, removed])

    def test_removal_wins_against_renewal_at_same_revision(self):
        self.model.server_now = 10
        self.remove(self.original)
        self.model.renew(self.original, 20)
        self.remove(self.original)
        removed = Grant(revision=1, generation=1, members=frozenset({"holder"}))
        self.assert_state("completed", removed, [removed])

    def test_permanent_grant_has_no_temporary_access_writes(self):
        self.model = AccessModel(deadline=None)
        original = self.model.grant
        self.model.server_now = 20
        self.model.renew(original, 30)
        self.remove(original)
        self.assert_state("permanent", original, [])

    def test_unsupported_issuer_has_no_writes(self):
        self.model = AccessModel(deadline=None, issuer_supported=False)
        original = self.model.grant
        self.model.server_now = 20
        self.model.renew(original, 30)
        self.remove(original)
        self.assert_state("permanent", original, [])


if __name__ == "__main__":
    unittest.main()
