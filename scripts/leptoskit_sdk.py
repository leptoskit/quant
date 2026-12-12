#!/usr/bin/env python3
"""The one place that knows how Quant pins the Leptoskit SDK.

A Leptoskit release publishes every crate in lockstep, so Quant names one
version: every `leptoskit*` workspace dependency pins it exactly
(`version = "=0.5.0"`), the three deployment Dockerfiles install the CLI at the
same version, and nothing is fetched from Git. `scripts/update-leptoskit.py`
moves the pin, `scripts/check-project.py` enforces it, and
`scripts/sync-leptoskit.py` schedules it.

The registry is the crates.io sparse index. `--index` accepts a directory with
the same layout so the tests and an offline check never touch the network.
"""

import json
import re
import tomllib
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Callable
from typing import Iterable
from typing import NamedTuple

INDEX_URL = "https://index.crates.io"
CLI_CRATE = "leptoskit_cli"
# The files a version bump writes, and the only files a sync PR may change.
# Everything else is a human's.
PINNED_FILES = (
    "Cargo.toml",
    "Dockerfile",
    "deploy/landing/Dockerfile",
    "deploy/relay/Dockerfile",
)
MANAGED_FILES = (*PINNED_FILES, "Cargo.lock")
STABLE = re.compile(r"(\d+)\.(\d+)\.(\d+)")
PINNED = re.compile(r'(?m)^(leptoskit[a-z0-9_]* = \{ version = ")=[^"]*(")')
DOCKER_PIN = re.compile(r"(?m)^ARG LEPTOSKIT_VERSION=[0-9]+\.[0-9]+\.[0-9]+$")


class RegistryUnavailable(Exception):
    """The registry did not answer with a crate index."""


class Entry(NamedTuple):
    """One published version of one crate."""

    version: str
    yanked: bool


@dataclass(frozen=True)
class Selection:
    """What the scheduler may adopt, or why it may not.

    `version` is `None` whenever the registry cannot satisfy the whole
    release, and `reason` is written for a CI log or a maintainer, not for a
    stack trace.
    """

    version: str | None
    reason: str


def parse_version(text: str) -> tuple[int, int, int] | None:
    """A stable semver triple, or `None` for pre-releases and ranges."""
    match = STABLE.fullmatch(text.strip())
    if match is None:
        return None
    return tuple(int(part) for part in match.groups())


def compatibility_line(version: str) -> tuple[int, ...]:
    """The versions a patch bump may cross without a compatibility commit.

    `0.x` is unstable, so its minor is the compatibility boundary: Quant may
    adopt `0.5.3` on `0.5.0` alone, and only a human may move to `0.6.0`.
    From `1.0` on, the major is.
    """
    parsed = parse_version(version)
    if parsed is None:
        raise ValueError(f"not a stable version: {version!r}")
    major, minor, _ = parsed
    return (0, minor) if major == 0 else (major,)


def same_line(candidate: str, current: str) -> bool:
    return compatibility_line(candidate) == compatibility_line(current)


def crate_path(name: str) -> str:
    """Where a crate sits in the sparse index."""
    if len(name) == 1:
        return f"1/{name}"
    if len(name) == 2:
        return f"2/{name}"
    if len(name) == 3:
        return f"3/{name[0]}/{name}"
    return f"{name[:2]}/{name[2:4]}/{name}"


def parse_index(text: str) -> list[Entry]:
    entries = []
    for line in text.splitlines():
        if not line.strip():
            continue
        record = json.loads(line)
        entries.append(Entry(version=record["vers"], yanked=bool(record.get("yanked", False))))
    return entries


def read_index(name: str, *, index: Path | None = None, timeout: float = 20.0) -> list[Entry]:
    """Every published version of `name`, from the sparse index or a fixture."""
    if index is not None:
        fixture = index / crate_path(name)
        if not fixture.is_file():
            return []
        return parse_index(fixture.read_text())
    url = f"{INDEX_URL}/{crate_path(name)}"
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            return parse_index(response.read().decode())
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return []
        raise RegistryUnavailable(f"{name}: {url} answered {error.code}") from error
    except urllib.error.URLError as error:
        raise RegistryUnavailable(f"{name}: {url} is unreachable: {error.reason}") from error


def workspace_sdk_crates(manifest: str) -> list[str]:
    """The Leptoskit crates Quant depends on, as the manifest declares them."""
    dependencies = tomllib.loads(manifest)["workspace"]["dependencies"]
    return sorted(name for name in dependencies if name == "leptoskit" or name.startswith("leptoskit_"))


def pinned_version(manifest: str) -> str:
    """The exact version every Leptoskit workspace dependency names."""
    pins = {
        value["version"]
        for name, value in tomllib.loads(manifest)["workspace"]["dependencies"].items()
        if (name == "leptoskit" or name.startswith("leptoskit_")) and isinstance(value, dict)
    }
    if len(pins) != 1:
        raise ValueError(f"Leptoskit pins disagree: {sorted(pins)}")
    pin = pins.pop()
    match = re.fullmatch(r"=(\d+\.\d+\.\d+)", pin)
    if match is None:
        raise ValueError(f"expected an exact `=X.Y.Z` version, found {pin!r}")
    return match.group(1)


def replace_pinned_versions(manifest: str, version: str) -> tuple[str, int]:
    """Rewrite every exact Leptoskit pin, returning the count that changed."""
    return PINNED.subn(lambda match: f'{match.group(1)}={version}{match.group(2)}', manifest)


def dockerfile_version(dockerfile: str) -> str:
    matches = DOCKER_PIN.findall(dockerfile)
    if len(matches) != 1:
        raise ValueError(f"expected one ARG LEPTOSKIT_VERSION, found {len(matches)}")
    return matches[0].removeprefix("ARG LEPTOSKIT_VERSION=")


def replace_dockerfile_version(dockerfile: str, version: str) -> tuple[str, int]:
    return DOCKER_PIN.subn(f"ARG LEPTOSKIT_VERSION={version}", dockerfile)


def missing_crates(
    version: str,
    crates: Iterable[str],
    read: Callable[[str], list[Entry]],
) -> list[str]:
    """Every crate the release does not publish at `version`, or published yanked."""
    missing = []
    for crate in sorted([*crates, CLI_CRATE]):
        published = next((entry for entry in read(crate) if entry.version == version), None)
        if published is None:
            missing.append(crate)
        elif published.yanked:
            missing.append(f"{crate} (yanked)")
    return missing


def select_release(
    current: str,
    crates: Iterable[str],
    read: Callable[[str], list[Entry]],
) -> Selection:
    """The newest complete release in `current`'s compatibility line.

    Complete means every crate Quant uses and the CLI published at that
    version, none of them yanked. A release that is published in part, or
    outside the line, is never adopted: adopting it would leave Quant on a
    half-migrated source that cannot resolve, or reset a human's
    compatibility work.
    """
    current_line = compatibility_line(current)
    entries = read("leptoskit")
    current_entry = next((entry for entry in entries if entry.version == current), None)
    if current_entry is not None and current_entry.yanked:
        return Selection(None, f"the pinned {current} is yanked upstream; pick another release by hand")
    line = sorted(
        (
            entry.version
            for entry in entries
            if parse_version(entry.version) is not None
            and not entry.yanked
            and compatibility_line(entry.version) == current_line
        ),
        key=parse_version,
    )
    if not line:
        return Selection(None, f"no published release in the {format_line(current_line)} line yet")
    newest = line[-1]
    if parse_version(newest) <= parse_version(current):
        return Selection(None, f"already current at {current}")

    incomplete = missing_crates(newest, crates, read)
    if incomplete:
        return Selection(
            None,
            f"{newest} is not published for every crate yet: {', '.join(incomplete)}",
        )
    return Selection(newest, f"{newest} is published for every crate")


def format_line(line: tuple[int, ...]) -> str:
    return ".".join(str(part) for part in line)


def main() -> None:
    """`python3 scripts/leptoskit_sdk.py version` prints the pinned release."""
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["version"])
    parser.add_argument("--manifest", type=Path, default=Path("Cargo.toml"))
    arguments = parser.parse_args()
    print(pinned_version(arguments.manifest.read_text()))


if __name__ == "__main__":
    main()
