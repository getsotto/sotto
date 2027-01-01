# Contributing to Sotto

Thank you for your interest in contributing to Sotto.

Sotto is a zero-knowledge secret sync tool: one Rust crypto core, a native CLI, an Axum
server that stores ciphertext only, and a browser client that runs the same core through
WebAssembly. The end-to-end flow works (encrypt locally, sync, decrypt on another device,
share a one-time link, team grants and rotation). It is pre-1.0 and has not had a
third-party cryptographic audit - see [SECURITY.md](SECURITY.md).

The fastest way in is a labelled
[good first issue](https://github.com/getsotto/sotto/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22).
Questions that are not bugs belong in
[Discussions](https://github.com/getsotto/sotto/discussions).

## Ways in

You do not need to touch cryptography to help.

- **Docs and copy.** README, CLI `--help` text, and the landing page. Prose uses British
  English (organisation, initialise, behaviour) and plain hyphens, never em dashes.
- **CLI affordances.** Completions already exist (`sotto completions bash`); wiring them
  into `install.sh`, adding examples to `--help`, and Windows PATH notes are typical
  first issues.
- **Tests and fixtures.** Anything that makes a failure mode obvious without expanding
  the crypto surface.
- **Crypto and the server** are welcome too, but start a discussion or issue first.
  Unaudited cryptography is a first-class review concern.

Search existing issues before opening a new one. Security reports go privately per
[SECURITY.md](SECURITY.md), never as a public issue.

## Getting started

1. Fork the repository and clone your fork.
2. Install Rust with Rustup and ensure stable Rust 1.89 or newer is active.
3. Install the required toolchain components:

```sh
rustup component add clippy rustfmt
rustup target add wasm32-unknown-unknown
```

4. Build the workspace:

```sh
cargo build --workspace
```

5. Run the full test suite:

```sh
cargo test --workspace
```

## Frontend development

The web client uses Node.js 22 and wasm-pack 0.15.0, alongside the Rust and
`wasm32-unknown-unknown` prerequisites above. Install wasm-pack using the
[official installation instructions](https://wasm-bindgen.github.io/wasm-pack/installer/).
Run `wasm-pack --version` to confirm it reports 0.15.0. If the installer selected
a newer version, use the [v0.15.0 release](https://github.com/wasm-bindgen/wasm-pack/releases/tag/v0.15.0)
to match CI. Then run the following from the repository root:

```sh
cd web
npm ci
npm run build:wasm
npm run typecheck
```

`npm run build:wasm` generates the WebAssembly bindings required before
typechecking. `npm run dev` generates those bindings and starts the Vite
development server. `npm run build` generates bindings and creates a production
bundle. `npm run smoke` generates Node bindings and checks that the crypto core
loads.

To run the development server against the local API, first follow the
[server setup](README.md#running-the-server) in the README. Browser regression
tests also need Postgres, Playwright and the e2e fixture described in
[web/e2e/README.md](web/e2e/README.md); viewing the landing page does not
exercise authenticated vault flows.

## Branches and pull requests

- Keep branches focused on a single change or issue.
- Rebase or merge from the main branch before opening a pull request to keep your branch current.
- Prefer descriptive branch names and PR titles.
- Link issues or RFC discussions from the PR description.

## Issues

Use the issue templates. Search existing issues first. Bug reports need the command, the
expected behaviour, and the observed behaviour. Feature ideas start with the problem, not
the patch.

## Coding standards

- Follow Rust idioms and keep code readable.
- Prefer explicit error handling and clear type boundaries.
- Use existing crate abstractions when possible.
- Keep contributions aligned with the repository's architecture:
  - `crates/core` - shared cryptographic types and implementation.
  - `crates/cli` - native command-line interface.
  - `crates/server` - API server and sync backend.
  - `crates/wasm` - browser/WebAssembly bindings.

## Formatting and linting

Prose - comments, docs, UI copy, and error messages - uses British English spelling
(organisation, initialise, behaviour) and plain hyphens or commas, never em dashes.
Identifiers, wire-format keys, SQL schema names, and external API tokens (e.g. the
`Authorization` header, serde's `Serialize`) keep their canonical spelling.

Run formatting and lint checks before submitting a PR.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

## Translating the README and guides

Edit the root `README.md` for British English and `i18n/po/{es,fr,de,pt-BR}.po`
for Spanish, French, German and Brazilian Portuguese. English is authoritative.
For agent tasks, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/agent-workflows/`.
For compatibility guides, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/compatibility/`.
For installation, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/installing/`.
For scripting, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/cli-scripting/`.
For local history, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/local-history/`.
For billing transfers, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/cloud-billing-transfer/`.
Keep button labels and quoted messages as they appear on the Cloud page.
For Cloud email contacts, edit `es.po`, `fr.po`, `de.po` or `pt-BR.po` under `i18n/po/cloud-email/`. Keep interface labels as they appear on the Cloud page.
The refresh command generates the translated READMEs and guides for readers on
GitHub. Keep the English file destinations in the guide catalogues. The generator links to the README sections in the same language.

Install GNU Gettext (`gettext` on Ubuntu or Homebrew) and the same mdBook tools as CI:

```sh
cargo install --locked mdbook --version 0.5.4
cargo install --locked mdbook-i18n-helpers --version 0.4.0
```

After editing English prose or a translation, run:

```sh
scripts/refresh-readme-i18n
scripts/check-readme-i18n
```

The refresh command merges English passages into each catalogue and rebuilds the
translated documents. Commit the changed catalogues and Markdown together. CI runs
`scripts/refresh-readme-i18n --check` to detect stale files and reports the
language and English passage for each outstanding translation.

Use a PO editor to edit the `msgstr` translation. When a passage changes,
Gettext may carry over the previous translation and mark it `fuzzy`. Review
the new English, update the translation and clear that flag when ready.
Untranslated and fuzzy passages appear in English, so English fixes can merge
while translation review is pending. Fluent reviewers are especially welcome
for security wording.

Translate prose only. Preserve commands, fenced and inline code, URLs, links,
heading levels, tables, warning markers and the first-line language navigation.
Links to translated headings should use the heading in that language.

To add a README language, register its filename in `TRANSLATIONS` in
`scripts/check-readme-i18n` and add its link to the first line of `README.md`.
Initialise the catalogue from the current English README. For example, for Italian run

```sh
scripts/refresh-readme-i18n --readme-pot |
  msginit --no-translator --no-wrap --locale=it --input=- -o i18n/po/it.po
```

Set the project and translator details in the new catalogue, translate the
entries and run the refresh and checks above to generate the published README.

## Tests

- For repeatable manual journey checks, use the [UX validation session template](UX-VALIDATION.md).
  It records environment, evidence levels, failure and recovery paths without exposing real secrets.
- Add tests for new behaviour and regressions.
- Run the workspace test suite locally:

```sh
cargo test --workspace
```

- CLI tests that need an OS session run serially in CI with a disposable keyring.
  Keep `SOTTO_TEST_DISPOSABLE_KEYRING` unset on your usual account. A temporary
  `SOTTO_DATA_DIR` only isolates the database.

- To run the core codec fuzz smoke checks, follow the [fuzzing guide](.ci/core-fuzz.md).

- The native Linux X11 clipboard smoke test is opt-in; the normal headless suite skips it.
  On a Debian/Ubuntu CI runner install `xvfb` and `xauth` (for example,
  `sudo apt-get install --no-install-recommends xvfb xauth`), then run:

```sh
scripts/clipboard-x11-smoke
```

  The test starts its own authenticated, disposable Xvfb session, verifies the helper's
  readiness acknowledgement, exact contents, replacement preservation and expiry clearing,
  and reaps the helper and display processes. It never uses the inherited desktop.
  Only the test executable uses a shortened expiry; the shipped CLI retains 45 seconds.

- When working on server or integration behaviour, use the existing crate test harnesses.

- To collect native Rust coverage with database tests enabled, follow the
  [coverage baseline guide](.ci/rust-coverage.md). It explains the disposable database,
  pinned tool, report files and measurement exclusions. Coverage is used to find missing
  behaviour checks; there is no minimum percentage gate.

- Run the script policy tests too (Python 3.11 or newer; CI uses 3.12):

```sh
python3 -B -m unittest discover -s scripts/tests -v
```

For the focused encoding and envelope proofs, see the [Kani guide](.ci/kani.md).
It documents the pinned verifier, reproduction command, input bounds and what the proofs
do not establish. Keep normal tests alongside those proofs.

- For the merge-required assurance checks, see the [assurance guide](.ci/assurance.md).
  It explains same-run completion validation, the required-check manifest and local fixtures.

- For server authorisation and transaction assurance, see the [server assurance guide](.ci/server-assurance.md).
  It explains the required Postgres mode, scenario completion marker and current coverage boundary.

## Supply-chain policy

This repository includes `deny.toml` for dependency and licence checks. Validate the supply-chain policy locally with:

```sh
cargo deny check
```

Run `scripts/check-cargo-audit` too (Python 3.11 or newer and `cargo-audit` exactly 0.22.2).
CI uses Python 3.12.
See the [lockfile audit guide](.ci/cargo-audit.md) for installation, policy tests and
the rules for reviewing or removing dormant lockfile exceptions.

## Security

- Sotto is a cryptographic project, and security is a first-class concern.
- Do not introduce unstable or unaudited cryptography without a strong review.
- If you discover a security issue, please report it privately if possible.

## Licence

Sotto is licensed under the [Apache License 2.0](LICENSE). By contributing, you agree that your contributions will be licensed under the same licence.

## Developer Certificate of Origin

Every commit must be signed off under the [Developer Certificate of Origin](https://developercertificate.org) (DCO). Signing off certifies that you wrote the change or otherwise have the right to submit it under the project's licence.

Add a `Signed-off-by` line to each commit with the `-s` flag:

```sh
git commit -s
```

This appends a line like `Signed-off-by: Your Name <you@example.com>` using your git identity. If a branch already has unsigned commits, fix them with:

```sh
git rebase --signoff main
```

Pull requests with unsigned commits cannot be merged.

## Notes

- Sotto is pre-1.0 and has not had a third-party cryptographic audit. Honest guidance:
  useful for team development and staging secrets today; keep production crown jewels
  elsewhere until the audit. See [SECURITY.md](SECURITY.md) and [THREAT-MODEL.md](THREAT-MODEL.md).

## Rehearse a release

Update the workspace and web versions and their lockfiles. Add
`release-notes/X.Y.Z.md` and link it from `COMPATIBILITY.md`. Run
`scripts/release-candidate` with Python 3.11 or later, then pass the printed
tag to `RELEASE_TAG=vX.Y.Z scripts/check-release`. Keep the consumer workflow
pinned to a published CLI until the new archives are available.

Release PRs run the same five test, build and packaging jobs as tags.
Only a tag push can upload the archives, sign them and publish the release.
Follow the [publication checklist](.ci/assurance.md#authorise-publication) for
the nightly campaign and administrator clearance. Check the rehearsal and
the PostgreSQL upgrade job before tagging the merged commit. The image workflow validates the tag independently. After publication,
run [Verify published release](SECURITY.md#check-installation-on-native-runners)
with the reviewed merge commit and latest image checks enabled. Wait for
all five native installations to pass, then update
`SOTTO_TEST_VERSION` in the action consumer workflow.

The `action companions` job in `.github/workflows/ci.yml` has its own CLI pin,
because Sotto Check accepts one exact version. After an Action release that supports
the new CLI, update that pin and every Action commit in the job together.

With PostgreSQL 16 binaries on your PATH, run `scripts/rehearse-upgrade`
as an unprivileged user. It creates a private socket-only cluster, seeds
schema 82, applies later SQL migrations and restores a custom-format dump
into a second database. It checks fixtures without using a deployed database.
SQLx migration bookkeeping and the operational backup drill remain separate.
