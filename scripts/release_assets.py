"""Verify the artefacts downloaded for a published Sotto release."""

import hashlib
from pathlib import Path
import re
import stat
import subprocess


REPO = "getsotto/sotto"
WORKFLOW = f"{REPO}/.github/workflows/release.yml"
ISSUER = "https://token.actions.githubusercontent.com"
CHECKSUMS = "SHA256SUMS"
BUNDLE_SUFFIX = ".sigstore.json"


def _checksummed_assets(tag: str) -> set[str]:
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError(f"invalid release tag: {tag!r}")
    targets = (
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
    )
    return {
        *(f"sotto-{tag}-{target}.tar.gz" for target in targets),
        f"sotto-{tag}-x86_64-pc-windows-msvc.zip",
        "sotto-workspace.spdx.json",
        "sotto-access-v1.openapi.yaml",
    }


def expected_assets(tag: str) -> set[str]:
    """Return the exact release asset names, including signature bundles."""
    signed = _checksummed_assets(tag) | {CHECKSUMS}
    return signed | {name + BUNDLE_SUFFIX for name in signed}


def _verify_checksums(directory: Path, expected: set[str]) -> dict[str, str]:
    # Each GNU sha256sum record contains a digest, two spaces, a name and a newline.
    size = sum(67 + len(name) for name in expected)
    with (directory / CHECKSUMS).open("rb") as source:
        manifest = source.read(size + 1)
    if len(manifest) != size or not manifest.endswith(b"\n"):
        raise ValueError("invalid SHA256SUMS size or line ending")

    digests = {}
    for line in manifest[:-1].split(b"\n"):
        match = re.fullmatch(rb"([0-9a-f]{64})  ([a-zA-Z0-9_.-]+)", line)
        if match is None:
            raise ValueError("malformed SHA256SUMS entry")
        digest, filename = match.groups()
        name = filename.decode("ascii")
        if name not in expected or name in digests:
            raise ValueError(f"unexpected or duplicate SHA256SUMS entry: {name}")
        digests[name] = digest.decode("ascii")
    if digests.keys() != expected:
        raise ValueError("SHA256SUMS is missing release assets")

    for name, digest in digests.items():
        with (directory / name).open("rb") as source:
            hasher = hashlib.sha256()
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                hasher.update(chunk)
        if hasher.hexdigest() != digest:
            raise ValueError(f"checksum mismatch: {name}")
    return digests


def verify_assets(directory: Path, tag: str, sha: str) -> dict[str, str]:
    """Verify a fresh release download and return its archive checksums."""
    checksummed = _checksummed_assets(tag)
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError(f"invalid release commit SHA: {sha!r}")
    expected = expected_assets(tag)
    ref = f"refs/tags/{tag}"
    try:
        if not stat.S_ISDIR(directory.lstat().st_mode):
            raise ValueError(f"expected a release asset directory: {directory}")
        entries = {path.name: path for path in directory.iterdir()}
        if entries.keys() != expected:
            missing = sorted(expected - entries.keys())
            extra = sorted(entries.keys() - expected)
            raise ValueError(f"incorrect release inventory (missing {missing}, extra {extra})")
        for path in entries.values():
            metadata = path.lstat()
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_size == 0:
                raise ValueError(f"expected a non-empty regular release asset: {path.name}")
        digests = _verify_checksums(directory, checksummed)

        for name in sorted(checksummed | {CHECKSUMS}):
            subprocess.run(
                ["cosign", "verify-blob", "--bundle", str(directory / (name + BUNDLE_SUFFIX)),
                 "--certificate-identity", f"https://github.com/{WORKFLOW}@{ref}",
                 "--certificate-oidc-issuer", ISSUER,
                 "--certificate-github-workflow-sha", sha, str(directory / name)],
                check=True, stdout=subprocess.DEVNULL,
            )
        for name in sorted(checksummed):
            subprocess.run(
                ["gh", "attestation", "verify", str(directory / name), "--repo", REPO,
                 "--source-digest", sha, "--source-ref", ref, "--signer-workflow", WORKFLOW],
                check=True, stdout=subprocess.DEVNULL,
            )
    except OSError as error:
        raise ValueError(f"could not verify release assets: {error}") from error

    return {name: digest for name, digest in digests.items() if name.endswith((".tar.gz", ".zip"))}
