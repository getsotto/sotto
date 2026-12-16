#!/usr/bin/env python3
"""Launch an MCP stdio session over OpenSSH."""

import argparse
import os
import re

SSH = "/usr/bin/ssh"
SSH_OPTIONS = (
    "BatchMode=yes",
    "ConnectTimeout=10",
    "ConnectionAttempts=1",
    "IdentityAgent=none",
    "IdentitiesOnly=yes",
    "PreferredAuthentications=publickey",
    "ForwardAgent=no",
    "ForwardX11=no",
    "ClearAllForwardings=yes",
    "ControlMaster=no",
    "ControlPath=none",
    "ControlPersist=no",
    "EscapeChar=none",
    "StrictHostKeyChecking=yes",
    "GlobalKnownHostsFile=none",
    "VerifyHostKeyDNS=no",
    "UpdateHostKeys=no",
)


def destination(value):
    user, _, host = value.partition("@")
    if (
        not re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_-]{0,31}", user)
        or len(host) > 253
        or not all(
            re.fullmatch(r"[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?", label)
            for label in host.split(".")
        )
    ):
        raise argparse.ArgumentTypeError("expected a simple username and DNS name as user@host")
    return value


def absolute_path(value):
    if not re.fullmatch(r"(?:/[a-zA-Z0-9._-]+)+", value) or any(
        part in {".", ".."} for part in value.split("/")
    ):
        raise argparse.ArgumentTypeError("expected a simple absolute file path")
    return value


def port_number(value):
    if not re.fullmatch(r"[0-9]{1,5}", value) or not 1 <= int(value) <= 65535:
        raise argparse.ArgumentTypeError("expected a port from 1 to 65535")
    return int(value)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("destination", type=destination)
    parser.add_argument("--identity", required=True, type=absolute_path)
    parser.add_argument("--known-hosts", required=True, type=absolute_path)
    parser.add_argument("--port", type=port_number)
    args = parser.parse_args(argv)

    command = [SSH, "-F", "/dev/null", "-T", "-o", f"IdentityFile={args.identity}"]
    for option in SSH_OPTIONS:
        command.extend(("-o", option))
    command.extend(("-o", f"UserKnownHostsFile={args.known_hosts}"))
    if args.port is not None:
        command.extend(("-p", str(args.port)))
    command.extend(("--", args.destination, "sotto-mcp"))
    os.execv(SSH, command)


if __name__ == "__main__":
    main()
