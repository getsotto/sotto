import contextlib
import io
import unittest
from unittest.mock import patch

import connect


class ConnectTests(unittest.TestCase):
    arguments = [
        "worker_1@mcp.example.org",
        "--identity", "/home/worker/.ssh/mcp-key",
        "--known-hosts", "/home/worker/.ssh/mcp-pins",
    ]

    def test_executes_fixed_ssh_command(self):
        for port in (None, "2222"):
            with self.subTest(port=port), patch("connect.os.execv") as execv:
                port_args = [] if port is None else ["--port", port]
                connect.main(self.arguments + port_args)
                ssh_port_args = [] if port is None else ["-p", port]
                execv.assert_called_once_with("/usr/bin/ssh", [
                    "/usr/bin/ssh", "-F", "/dev/null", "-T",
                    "-o", "IdentityFile=/home/worker/.ssh/mcp-key",
                    "-o", "BatchMode=yes",
                    "-o", "ConnectTimeout=10",
                    "-o", "ConnectionAttempts=1",
                    "-o", "IdentityAgent=none",
                    "-o", "IdentitiesOnly=yes",
                    "-o", "PreferredAuthentications=publickey",
                    "-o", "ForwardAgent=no",
                    "-o", "ForwardX11=no",
                    "-o", "ClearAllForwardings=yes",
                    "-o", "ControlMaster=no",
                    "-o", "ControlPath=none",
                    "-o", "ControlPersist=no",
                    "-o", "EscapeChar=none",
                    "-o", "StrictHostKeyChecking=yes",
                    "-o", "GlobalKnownHostsFile=none",
                    "-o", "VerifyHostKeyDNS=no",
                    "-o", "UpdateHostKeys=no",
                    "-o", "UserKnownHostsFile=/home/worker/.ssh/mcp-pins",
                    *ssh_port_args,
                    "--", "worker_1@mcp.example.org", "sotto-mcp",
                ])

    def assert_rejected(self, arguments):
        with patch("connect.os.execv") as execv, contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as failure:
                connect.main(arguments)
            self.assertEqual(failure.exception.code, 2)
            execv.assert_not_called()

    def test_invalid_destinations(self):
        for value in (
            "host", "@host", "user@", "-user@host", "user.name@host",
            "user@host:22", "user@[::1]", "user@-host", "user@host-",
            "user@host..example", "user@host.", "user@host_1", "user@höst",
            "user@host\n", "user@%h", "user@host${DOMAIN}", "user@@host",
            "user@" + "a" * 64, "user@" + ".".join(["a" * 63] * 4),
        ):
            with self.subTest(value=value):
                self.assert_rejected([value, *self.arguments[1:]])

    def test_invalid_paths(self):
        for index in (2, 4):
            for value in (
                "relative", "/", "~/key", "/~/key", "/tmp/has space",
                "/tmp/key\n", "/tmp/%h", "/tmp/%%", "/tmp/${HOME}/key",
                "/tmp/$HOME/key", "/tmp/$(id)", "/tmp/key*", "/tmp/key,other",
                "/tmp/../key", "/tmp/./key", "//tmp/key",
            ):
                with self.subTest(option=self.arguments[index - 1], value=value):
                    arguments = self.arguments.copy()
                    arguments[index] = value
                    self.assert_rejected(arguments)

    def test_invalid_ports(self):
        for value in ("0", "65536", "-1", "+22", "2.2", "２２", "22 ", "%p", "${PORT}"):
            with self.subTest(value=value):
                self.assert_rejected(self.arguments + ["--port", value])

    def test_extra_or_missing_arguments(self):
        for arguments in (
            self.arguments + ["other-command"],
            self.arguments + ["-o", "ProxyCommand=anything"],
            self.arguments + ["--po", "2222"],
            self.arguments[:3],
            [self.arguments[0], *self.arguments[3:]],
        ):
            with self.subTest(arguments=arguments):
                self.assert_rejected(arguments)


if __name__ == "__main__":
    unittest.main()
