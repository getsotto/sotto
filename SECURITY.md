# Security

Sotto is **pre-1.0 and has not undergone a third-party cryptographic audit.** Evaluate it
accordingly. This document describes the intended security model and its honest limitations.

## The guarantee: end-to-end encrypted, zero-knowledge

Secrets are encrypted on the client under keys derived from your **master password** and a
high-entropy **secret key**. Neither ever leaves your device (CLI) or browser tab (web), and the
server cannot derive them. The server stores **ciphertext plus minimal metadata** and can never read
your secret names or values.

- **Key hierarchy:** `master key = Argon2id(password, salt) combined with the secret key` → seals
  your account **X25519 keypair** → opens per-environment **vault-key grants** (the vault key
  sealed to each member's - or machine token's - public key) → the vault key wraps a per-secret
  **data key** → encrypts the name and value. Sharing seals the vault key to a teammate's public
  key; removing a member rotates the vault key and rewraps the data keys.
- **One implementation:** the crypto lives in `sotto-core` (Rust) and runs identically in
  the CLI (native) and the browser (WASM). A cross-implementation gate pins byte-for-byte test
  vectors so the two builds can't silently diverge.
- **Associated data (AAD)** binds every ciphertext to its location (environment, secret, version,
  field), so the server cannot swap, relocate, or mix blobs undetected.

## What the server *can* see (metadata)

Zero-knowledge covers **contents, not all metadata.** An operator or a database thief can observe:
your email and OAuth identity, the sharing/grant graph, approximate secret **sizes**, timestamps,
and per-environment revisions. Names and values are never exposed. A full database theft is not
brute-forceable, because the secret key is never stored server-side.

### Cloud client labels

The CLI leaves requests unlabelled by default. Set `SOTTO_CLIENT_CONTEXT=1` in the process
environment to opt in. Only the hosted origin `https://getsotto.co.uk` qualifies. Local commands,
self-hosted servers, login, discovery, grants, history and share links receive no label.

For an existing vault snapshot read, machine read or batch write, the CLI can add a single
`Sotto-Client-Context` header. An enabled `CI` flag gives `ci`. Otherwise, an enabled
`CODEX_THREAD_ID`, `CLAUDECODE`, `CURSOR_AGENT` or `GEMINI_CLI` flag gives `agent`.
Missing flags, empty strings, `0` and `false` are inactive after trimming and ignoring case.
When no flag qualifies the header is absent. An inherited flag can describe a parent process.
Labels never authorise an operation or identify who chose a command.

The header adds no identifiers, tool names, variable values, terminal events or behavioural scores.
There is no additional network call or local record. A labelled vault request stops on a redirect
to a different URL to prevent forwarding the header. Ordinary Cloud requests still use their
existing authentication. The Cloud access log can associate the label with the request path,
network address and time. Our usage reporting keeps only daily totals for each label.

Unset `SOTTO_CLIENT_CONTEXT` to stop sending labels. Either `SOTTO_TELEMETRY=off` (also
`0`, `false` or `no`) or `DO_NOT_TRACK=1` takes precedence over opt-in. Any other non-empty
`DO_NOT_TRACK` value except `0` also disables labels. See the
[CLI implementation and tests](crates/cli/src/remote/client_context.rs).

## Telemetry

A self-hosted **server** sends one anonymous version ping per day by default: a random instance
UUID (generated once, derived from nothing), the server version, and OS/arch - nothing else, and
never from the CLI, web client, or WASM. No IP addresses are stored on the receiving side. The
exact payload and the opt-out (`SOTTO_TELEMETRY=off`, or `DO_NOT_TRACK=1`) are documented in the
[README](README.md#telemetry); the complete implementation is
[`crates/server/src/telemetry.rs`](crates/server/src/telemetry.rs), and a unit test pins the
payload to exactly those four fields.

## Assurance surfaces

- **CLI - high assurance.** A native binary with a minimal, `cargo-deny`-audited dependency set and
  keys held in the OS keychain / process memory. This is the recommended surface for sensitive use.
- **Web - convenience, weaker.** The web client is **re-fetched from the server on every load**, so
  a server or host compromise can serve tampered code. It is hardened but is not the high-assurance
  path:
  - Strict **Content-Security-Policy** (no inline scripts, no third-party origins) and
    **Subresource Integrity** on all emitted assets.
  - The session is an **httpOnly, `Secure`, `SameSite=Lax` cookie** - not readable by JavaScript,
    so XSS cannot exfiltrate it (and it grants only ciphertext access regardless).
  - The master key and decryption keys exist **only in memory** for the tab's lifetime; nothing
    secret is written to `localStorage`.

  XSS in the served client is the primary residual web risk; we mitigate it and document the weaker
  posture rather than hide it.

## Verifying releases

### Check a complete release

For stable releases built with the signed workspace inventory and image
workflow after v0.15.0, use a trusted checkout, Python 3.12, GitHub CLI,
cosign and Skopeo. Take `sha` from the reviewed merge commit independently
of the tag. Set `tag` to the full version including `v`.

```sh
scripts/verify-release --tag "$tag" --sha "$sha" --require-latest
```

Omit `--require-latest` for historical versions. The command downloads all
16 assets into a temporary directory, checks seven hashes and eight Sigstore
bundles and verifies GitHub build attestations for each checksummed file.
It checks both signed image indexes by digest, including the version,
architectures and linked SBOM and provenance descriptors. It rechecks the
release inventory and tags before returning JSON with the verified digests.
It never installs a binary or changes a release. Treat any non-zero exit as
a failed check. The diagnostic on stderr identifies the step. Pin deployments
to the returned digests because tags can change after verification.

### Check installation on native runners

Once both publishers finish, run **Verify published release** on `main`
with the same independently selected tag and SHA. This read-only workflow
checks the complete release before it starts any installer. For example,
with the variables set as above, run the following command.

```sh
gh workflow run verify-release.yml -R getsotto/sotto --ref main \
  -f tag="$tag" -f sha="$sha" -f require_latest=true
```

Use `require_latest=false` for an earlier release. The workflow adds
`--include-archive-hashes` to the verifier. On success, the JSON `archives`
map contains the five verified archive filenames and their SHA-256 digests.
Each native runner requires both the matching digest and a valid signature.
It installs into a temporary directory, invokes that exact binary and checks
its version. Check all five jobs before recording a successful installation.

Pull requests rehearse the installation jobs with the signed v0.15.0
archives and the digests recorded in `scripts/tests/installer-baseline.json`.
This older release predates the full inventory checks. A successful rehearsal
only covers installation. Keep the fixture independent of the current
release and review any digest updates against the signed checksums.

### Retrieve the verification record

After a successful manual run, download the Actions artefact for that
attempt. Set `run` to the workflow run ID and `attempt` to its attempt number.

```sh
gh run download "$run" -R getsotto/sotto -n "published-release-$attempt" -D "verification-$run-$attempt"
```

Check `evidence.json` against the trusted workflow run on `main`. Its
`workflow_sha` identifies the verifier, while `report.sha` identifies the
release commit. The record includes the image digests, the latest-tag
check setting, the archive hashes and five installation receipts. A receipt
records the target, archive, digest, tag and CLI version after installation.

Pull requests produce `installer-rehearsal-N` for attempt N. These records
cover the historical installer baseline only. Neither kind of record grants
publication clearance. Actions retention applies. If a job fails, rerun
**all jobs** so the report and every receipt belong to the same attempt.

### Check individual artefacts

Tagged releases ship archives (tarballs for macOS/Linux, a `.zip` for Windows), a `SHA256SUMS`
file, and Sigstore signatures. Signing is **keyless**: each artefact's `.sigstore.json` bundle
binds it to this repository's release workflow identity via GitHub OIDC - there is no long-lived
signing key to steal. To verify, on macOS/Linux:

```sh
sha256sum --check --ignore-missing SHA256SUMS
cosign verify-blob \
  --bundle sotto-<version>-<target>.tar.gz.sigstore.json \
  --certificate-identity 'https://github.com/getsotto/sotto/.github/workflows/release.yml@refs/tags/<version>' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  sotto-<version>-<target>.tar.gz
```

On Windows (PowerShell), the same checks against the `.zip` archive:

```powershell
(Get-FileHash -Algorithm SHA256 sotto-<version>-x86_64-pc-windows-msvc.zip).Hash
# compare against the matching line in SHA256SUMS
cosign verify-blob `
  --bundle sotto-<version>-x86_64-pc-windows-msvc.zip.sigstore.json `
  --certificate-identity 'https://github.com/getsotto/sotto/.github/workflows/release.yml@refs/tags/<version>' `
  --certificate-oidc-issuer https://token.actions.githubusercontent.com `
  sotto-<version>-x86_64-pc-windows-msvc.zip
```

Replace `<version>` with the full tag including `v`. Both installers check the
checksum. Set `SOTTO_REQUIRE_SIGNATURE=1` to require Sigstore verification.
To install the exact archive you have already verified, also set
`SOTTO_VERSION` to its full tag and `SOTTO_ARCHIVE_SHA256` to its 64-character
lowercase SHA-256 digest. Use the digest of the platform archive from the
verified manifest. Both installers check the pin before extraction, even if a
replacement archive matches the newly downloaded checksum file. Leave the
pin unset for ordinary installs.

Without `SOTTO_REQUIRE_SIGNATURE=1`, a missing cosign executable or unavailable bundle
permits checksum-only installation. A failed verification always stops installation.

For releases built with the new publication workflow, verify the GitHub build
attestation against the expected source commit too. Use the same command for
`sotto-workspace.spdx.json`, which inventories the Rust workspace lockfile
including dependencies that may be absent from a particular binary.

```sh
gh attestation verify "$archive" --repo getsotto/sotto --source-digest "$sha" \
  --signer-workflow getsotto/sotto/.github/workflows/release.yml
```

The build checks archive reproducibility from the same staged files on
all targets. A second runner rebuilds the Linux x86-64 binary without
the Rust cache and compares it byte for byte. Other targets only have the
packaging check.

Verify the published multi-platform index by immutable digest for each of
`sotto-server` and `sotto-web`. The signed index includes BuildKit provenance
and software bills of materials for Linux amd64 and arm64.

```sh
image="ghcr.io/getsotto/sotto-server@$digest"
cosign verify --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity "https://github.com/getsotto/sotto/.github/workflows/images.yml@refs/tags/$version" "$image"
docker buildx imagetools inspect "$image"
```

For manual candidates use `refs/heads/main` in the identity. Both paths
require [administrator clearance](.ci/assurance.md#authorise-publication).
If promotion stops, inspect each version digest and rerun the failed job
with fresh clearance. Reuse the original OCI archives. A different digest
at an existing version blocks promotion. Check both versions before relying
on `latest`, which moves last and can lag after interruption.

The full threat model - adversaries, guarantees, and explicit non-goals - is published in
[THREAT-MODEL.md](./THREAT-MODEL.md).

## Not yet in place

Apple notarisation, reproducible builds, key transparency for the server's public-key
distribution, and a third-party audit are on the roadmap, not shipped. Until then, trust decisions
should reflect an unaudited pre-1.0 project.

## Reporting a vulnerability

Please report suspected vulnerabilities privately rather than opening a public issue. Email
**security@getsotto.dev** (or open a GitHub security advisory). We aim to acknowledge reports within
a few business days.
