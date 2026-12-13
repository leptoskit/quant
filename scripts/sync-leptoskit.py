#!/usr/bin/env python3
"""Decide whether the scheduled Quant SDK sync may run, and how far.

The scheduled job adopts a release only when every crate Quant uses and the CLI
published at one version, inside the pinned compatibility line. It never reads
Git history as a source, and it never rewrites a branch that carries a human's
compatibility work: a commit the bot did not author, or a change outside the
five managed files, stops the run and says so in the log.

`decide` is pure so the tests cover every guard without GitHub or Git.
"""

import argparse
import dataclasses
import json
import os
import subprocess
import sys
from pathlib import Path

import leptoskit_sdk

ROOT = Path(__file__).resolve().parent.parent
BRANCH = "chore/sync-leptoskit"
BOT_LOGINS = ("github-actions[bot]", "app/github-actions")
BOT_EMAILS = ("41898282+github-actions[bot]@users.noreply.github.com",)


@dataclasses.dataclass(frozen=True)
class Commit:
    """One commit's identity, as `git log` printed it."""

    name: str
    email: str
    committer_name: str
    committer_email: str

    def is_bot(self) -> bool:
        return self.name in BOT_LOGINS or self.email in BOT_EMAILS


@dataclasses.dataclass(frozen=True)
class Branch:
    """What the sync branch holds right now, if anything."""

    open_pr: int | None = None
    head_sha: str | None = None
    based_on_main: bool = True
    commits: tuple[Commit, ...] = ()
    changed_files: tuple[str, ...] = ()
    pinned_version: str | None = None

    @property
    def exists(self) -> bool:
        return self.head_sha is not None

    @property
    def bot_owned(self) -> bool:
        """The bot may force-update only a branch it wrote itself."""
        if not self.exists:
            return True
        if not self.commits or not all(commit.is_bot() for commit in self.commits):
            return False
        return set(self.changed_files) <= set(leptoskit_sdk.MANAGED_FILES)


@dataclasses.dataclass(frozen=True)
class Decision:
    needs_update: bool
    target_version: str | None
    current_version: str
    bot_owned: bool
    open_pr: int | None
    expected_sha: str
    reason: str
    definitely_skip: bool = False
    """True when a verification run is not wanted either (a duplicate or a block)."""

    def outputs(self) -> dict[str, str]:
        return {
            "needs_update": str(self.needs_update).lower(),
            "target_version": self.target_version or "",
            "current_version": self.current_version,
            "bot_owned": str(self.bot_owned).lower(),
            "open_pr": str(self.open_pr or ""),
            "expected_sha": self.expected_sha,
            "reason": self.reason,
        }


def decide(
    current: str,
    selection: leptoskit_sdk.Selection,
    branch: Branch,
    *,
    force: bool = False,
) -> Decision:
    common = {
        "current_version": current,
        "bot_owned": branch.bot_owned,
        "open_pr": branch.open_pr,
        "expected_sha": branch.head_sha or "",
    }
    if selection.version is None:
        return Decision(
            False,
            None,
            reason=selection.reason,
            definitely_skip=True,
            **common,
        )
    if not branch.bot_owned:
        return Decision(
            False,
            None,
            reason=(
                f"branch {BRANCH} carries work the sync bot did not write; "
                "leaving it for its author"
            ),
            definitely_skip=True,
            **common,
        )
    if branch.open_pr is not None and branch.pinned_version == selection.version:
        if branch.based_on_main and not force:
            return Decision(
                False,
                None,
                reason=(
                    f"open sync PR #{branch.open_pr} already targets {selection.version} "
                    "on current main; skipping the duplicate run"
                ),
                definitely_skip=True,
                **common,
            )
    return Decision(
        True,
        selection.version,
        reason=selection.reason,
        **common,
    )


def run(command: list[str]) -> str:
    return subprocess.run(
        command,
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def collect() -> Branch:
    """Read the sync branch, if it exists, without changing anything."""
    open_pr = None
    prs = json.loads(
        run(["gh", "pr", "list", "--head", BRANCH, "--base", "main", "--state", "open", "--json", "number"])
    )
    if prs:
        open_pr = int(prs[0]["number"])
    remote = "origin/" + BRANCH
    if subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", remote],
        cwd=ROOT,
        capture_output=True,
    ).returncode != 0:
        return Branch(open_pr=open_pr)
    head_sha = run(["git", "rev-parse", remote]).strip()
    base = "origin/main"
    commits = []
    for line in run(["git", "log", f"{base}..{remote}", "--format=%an%x00%ae%x00%cn%x00%ce"]).splitlines():
        fields = line.split("\x00")
        if len(fields) == 4:
            commits.append(Commit(*fields))
    changed = tuple(
        line
        for line in run(["git", "diff", "--name-only", f"{base}...{remote}"]).splitlines()
        if line
    )
    based_on_main = (
        subprocess.run(
            ["git", "merge-base", "--is-ancestor", base, remote],
            cwd=ROOT,
            capture_output=True,
        ).returncode
        == 0
    )
    pinned = None
    shown = subprocess.run(
        ["git", "show", f"{remote}:Cargo.toml"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if shown.returncode == 0:
        try:
            pinned = leptoskit_sdk.pinned_version(shown.stdout)
        except (ValueError, KeyError):
            pinned = None
    return Branch(
        open_pr=open_pr,
        head_sha=head_sha,
        based_on_main=based_on_main,
        commits=tuple(commits),
        changed_files=changed,
        pinned_version=pinned,
    )


def write_outputs(values: dict[str, str]) -> None:
    target = os.environ.get("GITHUB_OUTPUT")
    if not target:
        print(json.dumps(values, indent=2, sort_keys=True))
        return
    with open(target, "a") as output:
        for key, value in values.items():
            output.write(f"{key}={value}\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check"])
    parser.add_argument("--index", type=Path, help="Read a sparse-index fixture instead of crates.io.")
    parser.add_argument("--force", action="store_true", help="Re-run even when an open PR already targets the release.")
    parser.add_argument("--branch-json", type=Path, help="Read the branch state from a fixture instead of Git.")
    arguments = parser.parse_args()

    manifest = (ROOT / "Cargo.toml").read_text()
    current = leptoskit_sdk.pinned_version(manifest)
    crates = leptoskit_sdk.workspace_sdk_crates(manifest)
    try:
        selection = leptoskit_sdk.select_release(
            current,
            crates,
            lambda name: leptoskit_sdk.read_index(name, index=arguments.index),
        )
    except leptoskit_sdk.RegistryUnavailable as error:
        print(f"The registry is unavailable: {error}", file=sys.stderr)
        raise SystemExit(1) from None
    if arguments.branch_json is not None:
        raw = json.loads(arguments.branch_json.read_text())
        branch = Branch(
            open_pr=raw.get("open_pr"),
            head_sha=raw.get("head_sha"),
            based_on_main=raw.get("based_on_main", True),
            commits=tuple(Commit(**commit) for commit in raw.get("commits", [])),
            changed_files=tuple(raw.get("changed_files", [])),
            pinned_version=raw.get("pinned_version"),
        )
    else:
        branch = collect()
    decision = decide(current, selection, branch, force=arguments.force)
    print(decision.reason, flush=True)
    write_outputs(decision.outputs())


if __name__ == "__main__":
    main()
