# Managed worker MCP over SSH

Provision Sotto, the project and the reviewer assignment using the [managed workers guide](../MANAGED-WORKERS.md).

## Configure the SSH endpoint

Create a dedicated, unprivileged `sotto-reviewer` account with only the access needed for the project and assignment. OpenSSH invokes its login shell with `-c`, so use a system-owned POSIX shell whose non-interactive invocation skips account startup files. Keep the account home and startup files administrator-controlled. Use a dedicated sshd configuration with no `AcceptEnv` directives, including in imported configuration. Audit PAM session modules and any system SSH rc script for user-controlled settings or hooks. Keep session setup silent on stdout. [OpenSSH server configuration manual](https://man.openbsd.org/sshd_config)

```sshconfig
AllowUsers sotto-reviewer
PubkeyAuthentication yes
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitUserEnvironment no
PermitUserRC no
PermitTTY no
DisableForwarding yes
PermitTunnel no
AuthorizedKeysFile /etc/ssh/worker-authorized-keys/%u
AuthorizedKeysCommand none
ForceCommand /usr/local/libexec/sotto-reviewer-mcp
```

Have the external key management system populate `/etc/ssh/worker-authorized-keys/sotto-reviewer` with approved public keys, each prefixed with `restrict`. Keep the file and parent directory root-owned and readable by sshd during authentication. Exclude other key sources and trusted user CAs from this endpoint. [OpenSSH authorised keys format](https://man.openbsd.org/sshd#AUTHORIZED_KEYS_FILE_FORMAT)

Install this executable wrapper at `/usr/local/libexec/sotto-reviewer-mcp`. Keep the wrapper, its parent directories, the Sotto binary and the assignment under administrator control. Set `HOME` to the provisioned account home if it differs from the example. Supply any required runtime settings explicitly from administrator-controlled configuration.

```sh
#!/bin/sh
cd /srv/sotto/project || exit 1
exec /usr/bin/env -i PATH=/usr/bin:/bin HOME=/var/lib/sotto-runner \
    /usr/local/bin/sotto mcp --worker-file /var/lib/sotto-runner/assignments/reviewer
```

The wrapper uses the fixed assignment and ignores `SSH_ORIGINAL_COMMAND`. Reserve stdout for MCP messages and send diagnostics to stderr. Before reloading, run `sshd -t -f /path/to/sshd_config` and inspect the effective settings with `sshd -T -f /path/to/sshd_config`. Keep independent administrative access available during the rollout.

## Verify the host key and configure the client

Obtain the configured host public key and its SHA-256 fingerprint through an authenticated provisioning channel or administrative console. Use `ssh-keygen -lf /path/to/host_key.pub -E sha256` to check the fingerprint of the public key you received against that trusted fingerprint. Treat a network scan only as a candidate key source.

Install the verified public key in a dedicated known-hosts file. Prefix its key type and public key data with the exact client DNS name for port 22, such as `worker.example.org`, or with `[worker.example.org]:2222` for port 2222. Protect the pins file from untrusted changes and restrict the private identity to the client account. [OpenSSH known-hosts format](https://man.openbsd.org/sshd#SSH_KNOWN_HOSTS_FILE_FORMAT)

For a client using the `mcpServers` JSON format, configure a stdio server as follows.

```json
{
  "mcpServers": {
    "reviewer": {
      "command": "/usr/bin/python3",
      "args": [
        "/opt/sotto/agent-worker/connect.py",
        "sotto-reviewer@worker.example.org",
        "--identity", "/etc/sotto/client/reviewer-key",
        "--known-hosts", "/etc/sotto/client/reviewer-known-hosts",
        "--port", "2222"
      ]
    }
  }
}
```

Use the local interpreter and launcher paths. Omit `--port` for port 22. The identity must work without an agent or interactive prompt. Confirm a fresh MCP session can initialise and list tools. Investigate host key mismatches through the administrative channel before changing pins.

## Rotate and roll back

1. For planned host key rotation, verify the new public key independently and distribute its pin alongside the existing pin. Switch sshd to the replacement key, validate the configuration and reload. Verify the replacement fingerprint and MCP initialisation on a fresh connection, then remove the old pin once clients have moved over.
2. During the overlap, roll back by restoring the previous sshd host key configuration and reloading. If the old pin has already been removed, distribute its independently verified public key before switching back. Restore an old key only while it remains trusted.
3. For a compromised host key, remove its pin from clients immediately, replace the server key through the trusted provisioning channel and close affected sessions. Verify new connections against the replacement pin.
4. To rotate a client identity, stage its new public key through external key management, switch the client identity and verify a fresh session before retiring the old key. During a planned overlap, rollback uses the previous trusted identity. For a compromised identity, remove its authorised key immediately and terminate affected sessions.

## Rehearse recovery and measure performance

On a disposable Linux host with OpenSSH client and server binaries, Python
3.11 or later and an unprivileged user, build the CLI and run the rehearsal.

```sh
cargo build --locked -p sotto-cli --bin sotto
python3 deploy/agent-worker/rehearse.py target/debug/sotto
```

The test uses temporary keys and a loopback socket. It interrupts the
client after the handshake, reconnects, revokes the worker, rotates its
assignment and checks host pin rejection and recovery. No task is approved.
Linux runs this SSH check. Windows and macOS exercise the local worker
assignment through MCP without hosting the Linux SSH fixture.

Run the performance test separately on an idle machine.

```sh
cargo test --release --locked -p sotto-cli --test agent_benchmarks -- --ignored --nocapture
```

The JSON contains 20 process startup samples, elapsed time for 400 session
checks across four workers, and throughput for 400 local broker reservations.
The broker measurement excludes model inference and network time. Compare
like hardware, profiles and storage. The first launch can be substantially
slower. A manual run of the Agent workflow rehearsal saves JSON artefacts
for each Linux architecture. Timing variation alone does not fail CI.
