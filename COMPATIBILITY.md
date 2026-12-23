# Sotto compatibility

This page records the current CLI release, the version expectations of Sotto's maintained
adoption paths, and the platform evidence available for them. A declared target is not necessarily
covered by a real-CLI test. The evidence column says what has actually been exercised and links to
the source record where possible.

## CLI release baseline

Sotto v0.16.0 (unreleased) adds dotenv checks with machine tokens. See the [release notes](release-notes/0.16.0.md).

Sotto v0.15.0 adds project task policies and session inventories. Upgrade every runner before relying on project policy. See the [upgrade instructions](release-notes/0.15.0.md).

The latest published CLI at the time of Access qualification was
[v0.11.1](https://github.com/getsotto/sotto/releases/tag/v0.11.1), published on 25 November
2026. It includes the local MCP commands introduced in [PR #624](https://github.com/getsotto/sotto/pull/624).

The release workflow builds packages for macOS Apple Silicon and Intel, Linux x86_64 and ARM64,
and Windows x86_64. Its build and test matrix is defined in the
[CLI release workflow](.github/workflows/release.yml). Building a release target does not by itself
prove every interactive or keychain behaviour on that operating system.

## Sotto HTTP API

The CLI and web app request major version 1 with the `Sotto-API-Version: 1` header.
API versions are independent of Sotto release numbers. Requests without the header
default to version 1 so existing clients can keep using the same URLs.

To check a deployment, inspect the response headers from `GET /server/info`.

```sh
curl -i -H 'Sotto-API-Version: 1' "$SOTTO_SERVER/server/info"
```

Version-aware servers return `Sotto-API-Version: 1` and include `Sotto-API-Version`
in `Vary`. Older servers may ignore the request header and omit the response header.
Forward both headers through reverse proxies and honour `Vary` in shared caches.

Only the single value `1` is supported. Empty, repeated, comma-separated or unsupported
values return HTTP 400 with `X-Sotto-Error-Code: bad_request` before the operation runs.
Clients should ignore unfamiliar response fields. Breaking changes require a new major
version and must leave the unversioned default on version 1.

Health checks, operator routes, GitHub login and callback redirects, provider webhooks,
telemetry and Sotto Access use their own contracts.

## Sotto Access

The first mainline revision containing the complete version 1 server contract and web
navigation is `1cce26194223f004f3fec5441ef3bf1669cee1eb`. The proposed 0.12.0 release
uses the same schema. The source pair used for the release rehearsal is pinned below.

| Component | Qualification input |
| --- | --- |
| Sotto server, Caddyfile, web app and OpenAPI | [0.12.0 candidate source](https://github.com/getsotto/sotto/tree/2fe07addec009aea8c1412d754073cb93d13c143) |
| Spring Access client and restore rehearsal | [Access source](https://github.com/getsotto/sotto-access/tree/888d6dca3779fbd45069e506f64ee885d28a617b) |
| Canonical schema | [Version 1 OpenAPI](https://github.com/getsotto/sotto/blob/2fe07addec009aea8c1412d754073cb93d13c143/contracts/access/v1.openapi.yaml), SHA256 `e2b65d53b324ec1e32464d12d726676cbf0cd46b1a29486dcd105d7341485327` |

With Access disabled, the upgrade rehearsal started v0.11.1, created a session and a direct
environment grant, then restarted the candidate against the same PostgreSQL 16 database.
The existing session and grant worked after migrations 77 through 79, as did a fresh login
and a new direct grant. With Access enabled, the rehearsal started at the first complete
integration revision, kept the database, URLs and keys, and verified the original connection
receipt and scoped credential through Caddy after upgrading. [Reproduce the server upgrades](scripts/access-protocol-fixture.md#rehearse-a-server-upgrade)

To repeat the Spring checks, use an isolated checkout of each revision above. In the
Access checkout, set `contracts/sotto/revision` to the Sotto candidate commit for this run.
The Access runner checks the source revision and compares both schema files before starting
the server. Run its `--connections`, `--catalogue` and `--restore` gates against the Sotto
checkout and Caddy. The catalogue exercises browser sign in and request navigation. The
restore gate checks a database archive, owner rotation and permanent deletion. The separate
Playwright workflow navigation scenario exercises reviewer appointment and direct sharing
in different browser sessions. [Spring protocol gates](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/protocol-gate.md)

For the standalone `--application` sign in gate at this Access revision, provision a
disposable Access database, export its `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME`
and `SPRING_DATASOURCE_PASSWORD`, and run the following from the Access checkout. The test
configuration excludes database auto configuration, but the retention service needs JDBC
when the issuer is configured. Supplying the data source explicitly let all four sign in
tests run against the candidate. [Test database setup](https://github.com/getsotto/sotto-access/blob/888d6dca3779fbd45069e506f64ee885d28a617b/docs/database.md)

```sh
SPRING_MAIN_SOURCES=org.springframework.boot.jdbc.autoconfigure.DataSourceAutoConfiguration \
  scripts/run-protocol-gate --application "$sotto_checkout" "$caddy"
```

Self hosted Access backups have a 30 day recovery window. If Sotto also needs recovery,
replay the newest cumulative deletion journal before admitting traffic. [Sotto recovery prerequisites](deploy/ACCESS-ISSUER.md#check-connection-and-purge-status)

### Verify the published pair

After the approved Sotto release, resolve tag `v0.12.0` to its commit, compare the tagged
`contracts/access/v1.openapi.yaml` with the signed release asset and the Access copy, and
record both image manifest digests for `ghcr.io/getsotto/sotto-server:v0.12.0` and
`ghcr.io/getsotto/sotto-web:v0.12.0`. The tag workflows build the CLI, contract and images
from the same revision. Pin those digests and the tag commit when qualifying the separately
released Access image. [Release verification](SECURITY.md#verifying-releases) · [Image workflow](.github/workflows/images.yml)

## Adoption paths

The adoption paths below were surveyed on 1 November 2026.

| Path | CLI version policy | Declared scope | Current evidence and limits |
| --- | --- | --- | --- |
| [Homebrew tap](https://github.com/getsotto/homebrew-tap) | Formula currently packages v0.9.0. Users receive the formula's reviewed release. | macOS 15 or newer; Apple Silicon primary, Intel best-effort and Homebrew Tier 3. | Formula and package checks cover macOS 15 and 26 on Apple Silicon and Intel. The tap remains a preview. Workflow PR creation, a controlled bot-created update PR, and the isolated Apple Silicon identity smoke remain launch gates; the scheduled updater run and Intel identity smoke are also unverified. See the [readiness record](https://github.com/getsotto/homebrew-tap/blob/main/releases/READINESS.md). |
| [VS Code extension](https://github.com/getsotto/sotto-vscode) | Requires Sotto CLI 0.9.0 or newer. | Desktop VS Code 1.85 or newer on macOS, Windows, and Linux. Remote SSH, WSL, dev containers, and VS Code for the Web are unsupported. | Hosted extension tests pass on all three desktop operating systems with a probe CLI and VS Code 1.142.0. A real CLI check on macOS stopped at the expected missing-identity error before keychain access. Real unlock prompting, terminal echo, the declared VS Code minimum, and real-CLI behaviour on Windows and Linux are unverified. The extension is a local preview, not yet published to the Marketplace; see its [platform test record](https://github.com/getsotto/sotto-vscode/blob/main/spike/RESULTS.md). |
| [GitHub Action](https://github.com/getsotto/sotto-action) | The workflow author must choose an exact published `vX.Y.Z` CLI release. The action does not choose or float to the latest CLI automatically. Its CI currently tests with CLI v0.15.0; v0.4.0 was the first release with the full target set. | Linux x86_64 and ARM64, macOS x86_64 and ARM64, and Windows x86_64. | The action test workflow exercises its install paths across the release target matrix and validates failure cases on Linux and Windows. On 20 December 2026, [Action PR #60](https://github.com/getsotto/sotto-action/pull/60) verified CLI v0.15.0 through both the `PATH` entry and the returned `binary-path` output on all five targets, including native PowerShell on Windows ([run 50605023785](https://github.com/getsotto/sotto-action/actions/runs/50605023785)). Setup verifies and installs the binary only, so fetching and decryption happen in the later `sotto run` or `sotto export` step. This verifies installation behaviour for the pinned version, not every CLI runtime feature on every target. See the [action test workflow](https://github.com/getsotto/sotto-action/blob/main/.github/workflows/test.yml) and [platform documentation](https://github.com/getsotto/sotto-action#inputs-and-outputs). |
| [Example repo](https://github.com/getsotto/sotto-example) | Its Linux local-Sotto walkthrough currently pins CLI v0.9.0. This is a test pin, not a minimum supported version. | Nine language examples are checked on Linux, macOS, and Windows. | The language checks run on all three operating systems. The end-to-end local CLI walkthrough (`status`, `init`, `env`, `set`, `ls`, `run`, `import`, and `lock`/`unlock`) runs on Ubuntu with a disposable GNOME keyring; it does not establish local CLI or keychain behaviour on macOS or Windows. See the [example workflow](https://github.com/getsotto/sotto-example/blob/main/.github/workflows/check-examples.yml). |
| Local MCP | Requires a CLI release containing `sotto mcp`, available in v0.11.1. | Local MCP over stdio. No particular graphical agent host is certified. The CLI's platform targets do not on their own establish MCP support on each platform. | A manual stdio-client smoke used synthetic secrets on macOS 26.5.2 arm64 against source revision `153d85ab`. It exercised separate unlock, session expiry, secret injection, and suppression of child output from the MCP result. Linux and Windows MCP smoke tests and graphical-host tests have not been run. See the [agent workflow guide](AGENT-WORKFLOWS.md) for the supported interaction and security boundary. |

## Keeping this page accurate

Update this page with each CLI release and whenever an integration changes its minimum CLI
version, declared platform scope, or verified platform evidence. Keep platform claims tied to the
integration's own tests or recorded manual evidence. Where only source on `main` has the feature,
label it as unreleased until a published CLI includes it.

This page describes compatibility evidence, not security certification. Sotto is pre-1.0 and has
not had a third-party cryptographic audit; read the [security policy](SECURITY.md) before deciding
whether it suits your use.
