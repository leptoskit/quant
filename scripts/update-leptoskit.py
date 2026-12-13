#!/usr/bin/env python3
"""Pin Quant's SDK dependencies and build CLIs to a published Leptoskit release.

With no arguments the newest release every crate of the SDK published together
in the pinned compatibility line is adopted; a release Quant already has is a
no-op. `--version` names one release explicitly, which is how a human moves to
a new compatibility line. `--index` reads a fixture directory instead of the
crates.io sparse index; `--root` points at another checkout.

Nothing is fetched from Git. A run that cannot resolve the release restores
every managed file it touched, lockfile included, so a half-migrated checkout
is never left behind.
"""

import argparse
import subprocess
import sys
from pathlib import Path

import leptoskit_sdk

DEFAULT_ROOT = Path(__file__).resolve().parent.parent
PACKAGE_CHECKS = (
    (),  # Core default members.
    ("quant_app", "quant_model", "quant_phone", "quant_service"),
    ("relay", "relay_db"),
    ("landing", "landing_app", "landing_backend", "landing_shared"),
)


def choose(root: Path, revision: str | None, index: Path | None) -> leptoskit_sdk.Selection:
    manifest = (root / "Cargo.toml").read_text()
    current = leptoskit_sdk.pinned_version(manifest)
    crates = leptoskit_sdk.workspace_sdk_crates(manifest)

    def read(name: str) -> list[leptoskit_sdk.Entry]:
        return leptoskit_sdk.read_index(name, index=index)

    if revision is not None:
        if leptoskit_sdk.parse_version(revision) is None:
            raise SystemExit(f"Not a stable version: {revision!r}")
        if revision == current:
            return leptoskit_sdk.Selection(None, f"already current at {current}")
        missing = leptoskit_sdk.missing_crates(revision, crates, read)
        if missing:
            raise SystemExit(
                f"{revision} is not published for every crate: {', '.join(missing)}"
            )
        return leptoskit_sdk.Selection(revision, f"pinned to {revision} by hand")

    return leptoskit_sdk.select_release(current, crates, read)


def staged(root: Path, version: str) -> dict[Path, tuple[str, str]]:
    """The files a bump writes, with their old and new contents."""
    writes = {}
    manifest = root / "Cargo.toml"
    contents = manifest.read_text()
    updated, count = leptoskit_sdk.replace_pinned_versions(contents, version)
    if count < 1:
        raise SystemExit("No exact Leptoskit pins found in the root manifest")
    writes[manifest] = (contents, updated)
    for dockerfile in (root / "deploy" / "relay" / "Dockerfile", root / "deploy" / "landing" / "Dockerfile"):
        contents = dockerfile.read_text()
        updated, count = leptoskit_sdk.replace_dockerfile_version(contents, version)
        if count != 1:
            raise SystemExit(f"Expected one ARG LEPTOSKIT_VERSION in {dockerfile}")
        writes[dockerfile] = (contents, updated)
    # LeptosKit Cloud builds only the root Dockerfile: it is the relay's.
    root_dockerfile = root / "Dockerfile"
    contents = root_dockerfile.read_text()
    updated, count = leptoskit_sdk.replace_dockerfile_version(contents, version)
    if count != 1:
        raise SystemExit(f"Expected one ARG LEPTOSKIT_VERSION in {root_dockerfile}")
    writes[root_dockerfile] = (contents, updated)
    if updated != writes[root / "deploy" / "relay" / "Dockerfile"][1]:
        raise SystemExit(
            "Dockerfile must be a copy of deploy/relay/Dockerfile: cp deploy/relay/Dockerfile Dockerfile"
        )
    return writes


def write(writes: dict[Path, tuple[str, str]]) -> None:
    for path, (_, updated) in writes.items():
        path.write_text(updated)


def restore(writes: dict[Path, tuple[str, str]]) -> None:
    for path, (contents, _) in writes.items():
        path.write_text(contents)


def read_lockfile(root: Path) -> bytes | None:
    """The lockfile's exact bytes, or `None` when this checkout has none yet."""
    path = root / "Cargo.lock"
    return path.read_bytes() if path.is_file() else None


def restore_lockfile(root: Path, contents: bytes | None) -> None:
    """Put the lockfile back byte for byte, or remove the one Cargo created."""
    path = root / "Cargo.lock"
    if contents is None:
        path.unlink(missing_ok=True)
    else:
        path.write_bytes(contents)


def resolve(root: Path, check: bool) -> None:
    """Resolve the single lockfile, then compile what `check` asks for."""
    subprocess.run(["cargo", "update", "--workspace"], cwd=root, check=True)
    subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=root,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    if check:
        # Platform features remain separate, including in a single workspace.
        for packages in PACKAGE_CHECKS:
            command = ["cargo", "check", "--locked", "--all-targets"]
            for package in packages:
                command.extend(["-p", package])
            subprocess.run(command, cwd=root, check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--no-check",
        action="store_true",
        help="Resolve the lockfile; leave compilation to CI.",
    )
    parser.add_argument("--dry-run", action="store_true", help="Print the plan and change nothing.")
    parser.add_argument(
        "--version",
        help="Pin this release explicitly, such as a new compatibility line, instead of the newest compatible one.",
    )
    parser.add_argument(
        "--index",
        type=Path,
        help="Read a sparse-index fixture directory instead of index.crates.io.",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=DEFAULT_ROOT,
        help="The checkout to update (default: this one).",
    )
    arguments = parser.parse_args()
    root = arguments.root.resolve()

    config = root / ".cargo" / "config.toml"
    if config.exists() and "leptoskit" in config.read_text():
        raise SystemExit(f"Disable the local SDK override in {config} first (scripts/local-sdk.sh --off)")

    selection = choose(root, arguments.version, arguments.index)
    if selection.version is None:
        print(selection.reason, flush=True)
        return
    print(f"Leptoskit {selection.version}: {selection.reason}", flush=True)
    writes = staged(root, selection.version)
    if arguments.dry_run:
        for path, (contents, updated) in writes.items():
            changed = sum(
                1 for old, new in zip(contents.splitlines(), updated.splitlines()) if old != new
            )
            print(f"  {path.relative_to(root)}: {changed} line(s)", flush=True)
        return
    write(writes)
    lockfile = read_lockfile(root)
    try:
        resolve(root, check=not arguments.no_check)
    except subprocess.CalledProcessError:
        restore(writes)
        restore_lockfile(root, lockfile)
        print(
            "Cargo could not resolve the release; the pin and the lockfile were rolled back.",
            file=sys.stderr,
        )
        raise SystemExit(1) from None
    print(
        "Updated the application's single lockfile. Native host generation uses the matching CLI.",
        flush=True,
    )


if __name__ == "__main__":
    main()
