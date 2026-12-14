#!/usr/bin/env python3
"""Focused, offline tests for the Leptoskit release pinning.

No network and no GitHub: every registry answer is a fixture sparse index, and
the sync guards are exercised through their pure decision function.
"""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(SCRIPTS))

import leptoskit_sdk  # noqa: E402


def load(name: str, filename: str):
    """Import a hyphenated script as a module."""
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


update = load("update_leptoskit", "update-leptoskit.py")
sync = load("sync_leptoskit", "sync-leptoskit.py")

CRATES = ("leptoskit", "leptoskit_native", "leptoskit_cli")
# The tests below that drive the real `sync-leptoskit.py check` read this
# checkout's manifest, so they read its pin too instead of naming a release a
# bump would leave behind.
REPO_PIN = leptoskit_sdk.pinned_version((SCRIPTS.parent / "Cargo.toml").read_text())
MANIFEST = """[workspace]
members = []

[workspace.dependencies]
leptoskit = { version = "=0.5.0", default-features = false }
leptoskit_native = { version = "=0.5.0", default-features = false }
serde = "1"
"""
DOCKERFILE = """ARG RUST_VERSION=1.100.0
ARG LEPTOSKIT_VERSION=0.5.0

FROM rust AS build
ARG LEPTOSKIT_VERSION
RUN cargo install --locked leptoskit_cli --version "=${LEPTOSKIT_VERSION}"
"""


class Index:
    """A fixture sparse index in a temporary directory."""

    def __init__(self, **crates: list[tuple[str, bool]]) -> None:
        self.directory = Path(tempfile.mkdtemp())
        for name, entries in crates.items():
            path = self.directory / leptoskit_sdk.crate_path(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(
                "".join(
                    json.dumps({"name": name, "vers": version, "yanked": yanked}) + "\n"
                    for version, yanked in entries
                )
            )

    def read(self, name: str):
        return leptoskit_sdk.read_index(name, index=self.directory)


def complete(*versions: str, yanked: tuple[str, ...] = ()):
    """Every crate at each version, so a fixture can hold several releases."""
    return {crate: [(version, version in yanked) for version in versions] for crate in CRATES}


class SelectRelease(unittest.TestCase):
    def test_newer_complete_release_is_adopted(self):
        index = Index(**complete("0.5.0", "0.5.1"))
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertEqual(selection.version, "0.5.1")

    def test_already_current_is_a_no_op(self):
        index = Index(**complete("0.5.0"))
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("already current", selection.reason)

    def test_missing_release_is_a_no_op(self):
        """The state today: the registry has no 0.5.0 entry anywhere."""
        index = Index(**{crate: [("0.4.0", False)] for crate in CRATES})
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("no published release in the 0.5 line", selection.reason)

    def test_partial_crate_publication_is_refused(self):
        index = Index(
            leptoskit=[("0.5.0", False), ("0.5.1", False)],
            leptoskit_native=[("0.5.0", False)],
            leptoskit_cli=[("0.5.0", False), ("0.5.1", False)],
        )
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("leptoskit_native", selection.reason)

    def test_missing_cli_is_refused(self):
        index = Index(
            leptoskit=[("0.5.0", False), ("0.5.1", False)],
            leptoskit_native=[("0.5.0", False), ("0.5.1", False)],
            leptoskit_cli=[("0.5.0", False)],
        )
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("leptoskit_cli", selection.reason)

    def test_yanked_crate_is_refused(self):
        index = Index(
            leptoskit=[("0.5.0", False), ("0.5.1", False)],
            leptoskit_native=[("0.5.0", False), ("0.5.1", True)],
            leptoskit_cli=[("0.5.0", False), ("0.5.1", False)],
        )
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("leptoskit_native (yanked)", selection.reason)

    def test_yanked_pin_is_reported(self):
        index = Index(leptoskit=[("0.5.0", True)], leptoskit_native=[("0.5.0", True)])
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("yanked upstream", selection.reason)

    def test_a_new_compatibility_line_is_never_adopted_automatically(self):
        index = Index(**complete("0.5.0", "0.6.0"))
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)
        self.assertIn("already current", selection.reason)

    def test_prerelease_is_ignored(self):
        index = Index(**complete("0.5.0", "0.5.1-rc1"))
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertIsNone(selection.version)

    def test_newest_stable_in_line_wins(self):
        index = Index(**complete("0.5.0", "0.5.1", "0.5.2"))
        selection = leptoskit_sdk.select_release("0.5.0", CRATES, index.read)
        self.assertEqual(selection.version, "0.5.2")


class ManifestEditing(unittest.TestCase):
    def test_every_pin_moves_and_nothing_else_does(self):
        updated, count = leptoskit_sdk.replace_pinned_versions(MANIFEST, "0.5.1")
        self.assertEqual(count, 2)
        self.assertIn('leptoskit = { version = "=0.5.1", default-features = false }', updated)
        self.assertIn('leptoskit_native = { version = "=0.5.1", default-features = false }', updated)
        self.assertIn('serde = "1"', updated)

    def test_pinned_version_is_read_back(self):
        self.assertEqual(leptoskit_sdk.pinned_version(MANIFEST), "0.5.0")

    def test_disagreeing_pins_are_refused(self):
        broken = MANIFEST.replace('leptoskit_native = { version = "=0.5.0"', 'leptoskit_native = { version = "=0.4.0"')
        with self.assertRaises(ValueError):
            leptoskit_sdk.pinned_version(broken)

    def test_non_exact_pin_is_refused(self):
        broken = MANIFEST.replace('version = "=0.5.0", default-features = false }\nleptoskit_native', 'version = "0.5", default-features = false }\nleptoskit_native', 1)
        with self.assertRaises(ValueError):
            leptoskit_sdk.pinned_version(broken)

    def test_dockerfile_version_round_trips(self):
        self.assertEqual(leptoskit_sdk.dockerfile_version(DOCKERFILE), "0.5.0")
        updated, count = leptoskit_sdk.replace_dockerfile_version(DOCKERFILE, "0.5.1")
        self.assertEqual(count, 1)
        self.assertEqual(leptoskit_sdk.dockerfile_version(updated), "0.5.1")

    def test_dockerfile_without_a_pin_is_refused(self):
        with self.assertRaises(ValueError):
            leptoskit_sdk.dockerfile_version("FROM scratch\n")


class StagedFiles(unittest.TestCase):
    LOCKFILE = b"""version = 4

[[package]]
name = "quant"
version = "0.1.0"
"""

    def project(self) -> Path:
        root = Path(tempfile.mkdtemp())
        (root / "Cargo.toml").write_text(MANIFEST)
        for directory in ("deploy/relay", "deploy/landing"):
            (root / directory).mkdir(parents=True)
            (root / directory / "Dockerfile").write_text(DOCKERFILE)
        (root / "Dockerfile").write_text(DOCKERFILE)
        return root

    def run_update(
        self, root: Path, index: Index, cargo: str, *extra: str
    ) -> subprocess.CompletedProcess[str]:
        """Run the updater with a stub cargo instead of resolving for real."""
        binary = Path(tempfile.mkdtemp()) / "cargo"
        binary.write_text(cargo)
        binary.chmod(0o755)
        environment = {**os.environ, "PATH": f"{binary.parent}{os.pathsep}{os.environ['PATH']}"}
        return subprocess.run(
            [
                sys.executable,
                str(SCRIPTS / "update-leptoskit.py"),
                "--root",
                str(root),
                "--index",
                str(index.directory),
                *extra,
            ],
            capture_output=True,
            text=True,
            env=environment,
        )

    def stub_cargo(self, fail: str) -> str:
        """A cargo that resolves and rewrites the lock, then fails on `fail`."""
        return (
            "#!/bin/sh\n"
            'if [ "$1" = update ]; then\n'
            "  printf 'rewritten by cargo\\n' > Cargo.lock\n"
            "  exit 0\n"
            "fi\n"
            f'if [ "$1" = {fail} ]; then\n'
            "  exit 1\n"
            "fi\n"
            "exit 0\n"
        )

    def assert_pinned_files_restored(self, root: Path) -> None:
        for path in leptoskit_sdk.PINNED_FILES:
            expected = MANIFEST if path == "Cargo.toml" else DOCKERFILE
            self.assertEqual((root / path).read_text(), expected, path)

    def test_bump_touches_exactly_the_pinned_files(self):
        root = self.project()
        writes = update.staged(root, "0.5.1")
        self.assertEqual(
            {path.relative_to(root).as_posix() for path in writes},
            set(leptoskit_sdk.PINNED_FILES),
        )
        for path, (_, updated) in writes.items():
            self.assertIn("0.5.1", updated, path)

    def test_a_dockerfile_without_the_arg_stops_the_run(self):
        root = self.project()
        (root / "deploy/landing/Dockerfile").write_text("FROM scratch\n")
        with self.assertRaises(SystemExit):
            update.staged(root, "0.5.1")

    def test_the_script_writes_and_resolves(self):
        root = self.project()
        binary = Path(tempfile.mkdtemp()) / "cargo"
        binary.write_text("#!/bin/sh\nexit 0\n")
        binary.chmod(0o755)
        index = Index(**complete("0.5.0", "0.5.1"))
        environment = {**os.environ, "PATH": f"{binary.parent}{os.pathsep}{os.environ['PATH']}"}
        result = subprocess.run(
            [sys.executable, str(SCRIPTS / "update-leptoskit.py"), "--root", str(root), "--index", str(index.directory), "--no-check"],
            capture_output=True,
            text=True,
            env=environment,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(leptoskit_sdk.pinned_version((root / "Cargo.toml").read_text()), "0.5.1")
        self.assertEqual(leptoskit_sdk.dockerfile_version((root / "Dockerfile").read_text()), "0.5.1")

    def test_a_failed_resolution_rolls_every_file_back(self):
        root = self.project()
        binary = Path(tempfile.mkdtemp()) / "cargo"
        binary.write_text("#!/bin/sh\nexit 1\n")
        binary.chmod(0o755)
        index = Index(**complete("0.5.0", "0.5.1"))
        environment = {**os.environ, "PATH": f"{binary.parent}{os.pathsep}{os.environ['PATH']}"}
        result = subprocess.run(
            [sys.executable, str(SCRIPTS / "update-leptoskit.py"), "--root", str(root), "--index", str(index.directory), "--no-check"],
            capture_output=True,
            text=True,
            env=environment,
        )
        self.assertEqual(result.returncode, 1)
        self.assertEqual((root / "Cargo.toml").read_text(), MANIFEST)
        self.assertEqual((root / "Dockerfile").read_text(), DOCKERFILE)

    def test_a_failed_metadata_restores_the_lockfile_cargo_rewrote(self):
        """Cargo writes the lock before a later check can fail, so it is a managed input."""
        root = self.project()
        lockfile = root / "Cargo.lock"
        lockfile.write_bytes(self.LOCKFILE)
        index = Index(**complete("0.5.0", "0.5.1"))
        result = self.run_update(root, index, self.stub_cargo("metadata"))
        self.assertEqual(result.returncode, 1)
        self.assertIn("rolled back", result.stderr)
        self.assertEqual(lockfile.read_bytes(), self.LOCKFILE)
        self.assert_pinned_files_restored(root)

    def test_a_failed_compile_restores_the_lockfile_cargo_rewrote(self):
        root = self.project()
        lockfile = root / "Cargo.lock"
        lockfile.write_bytes(self.LOCKFILE)
        index = Index(**complete("0.5.0", "0.5.1"))
        result = self.run_update(root, index, self.stub_cargo("check"))
        self.assertEqual(result.returncode, 1)
        self.assertEqual(lockfile.read_bytes(), self.LOCKFILE)
        self.assert_pinned_files_restored(root)

    def test_a_lockfile_cargo_created_is_removed_again(self):
        root = self.project()
        self.assertFalse((root / "Cargo.lock").exists())
        index = Index(**complete("0.5.0", "0.5.1"))
        result = self.run_update(root, index, self.stub_cargo("metadata"))
        self.assertEqual(result.returncode, 1)
        self.assertFalse((root / "Cargo.lock").exists())
        self.assert_pinned_files_restored(root)

    def test_an_already_current_checkout_is_a_no_op(self):
        root = self.project()
        index = Index(**complete("0.5.0"))
        result = subprocess.run(
            [sys.executable, str(SCRIPTS / "update-leptoskit.py"), "--root", str(root), "--index", str(index.directory), "--no-check"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("already current", result.stdout)
        self.assertEqual((root / "Cargo.toml").read_text(), MANIFEST)


class SyncGuards(unittest.TestCase):
    def branch(self, **overrides):
        commits = (
            sync.Commit(
                "github-actions[bot]",
                "41898282+github-actions[bot]@users.noreply.github.com",
                "GitHub",
                "noreply@github.com",
            ),
        )
        values = {
            "open_pr": 7,
            "head_sha": "a" * 40,
            "commits": commits,
            "changed_files": ("Cargo.toml", "Cargo.lock"),
            "pinned_version": "0.5.1",
        }
        values.update(overrides)
        return sync.Branch(**values)

    def test_no_release_means_no_run(self):
        decision = sync.decide("0.5.0", leptoskit_sdk.Selection(None, "no release yet"), self.branch())
        self.assertFalse(decision.needs_update)
        self.assertTrue(decision.definitely_skip)

    def test_a_new_release_is_applied(self):
        decision = sync.decide("0.5.0", leptoskit_sdk.Selection("0.5.1", "published"), sync.Branch())
        self.assertTrue(decision.needs_update)
        self.assertEqual(decision.target_version, "0.5.1")
        self.assertTrue(decision.bot_owned)

    def test_a_human_commit_stops_the_run(self):
        human = sync.Commit("Ifiok Jr.", "ifiok@example.com", "Ifiok Jr.", "ifiok@example.com")
        decision = sync.decide(
            "0.5.0",
            leptoskit_sdk.Selection("0.5.1", "published"),
            self.branch(commits=(human,)),
        )
        self.assertFalse(decision.needs_update)
        self.assertFalse(decision.bot_owned)
        self.assertIn("did not write", decision.reason)

    def test_a_human_change_outside_the_managed_files_stops_the_run(self):
        decision = sync.decide(
            "0.5.0",
            leptoskit_sdk.Selection("0.5.1", "published"),
            self.branch(changed_files=("Cargo.toml", "crates/quant_app/src/web.rs")),
        )
        self.assertFalse(decision.needs_update)
        self.assertIn("did not write", decision.reason)

    def test_a_duplicate_open_pr_is_skipped(self):
        decision = sync.decide(
            "0.5.0",
            leptoskit_sdk.Selection("0.5.1", "published"),
            self.branch(pinned_version="0.5.1"),
        )
        self.assertFalse(decision.needs_update)
        self.assertTrue(decision.definitely_skip)
        self.assertIn("already targets 0.5.1", decision.reason)

    def test_force_reruns_a_duplicate(self):
        decision = sync.decide(
            "0.5.0",
            leptoskit_sdk.Selection("0.5.1", "published"),
            self.branch(pinned_version="0.5.1"),
            force=True,
        )
        self.assertTrue(decision.needs_update)

    def test_a_stale_bot_branch_is_updated_from_its_own_head(self):
        decision = sync.decide(
            "0.5.0",
            leptoskit_sdk.Selection("0.5.1", "published"),
            self.branch(pinned_version="0.5.0"),
        )
        self.assertTrue(decision.needs_update)
        self.assertEqual(decision.expected_sha, "a" * 40)


def newer_patch(version: str) -> str:
    """The patch release after `version`, which a fixture index may publish."""
    major, minor, patch = leptoskit_sdk.parse_version(version)
    return f"{major}.{minor}.{patch + 1}"


class RepoIndex:
    """A fixture index covering every crate the real workspace declares."""

    def __init__(self, *versions: str) -> None:
        manifest = (SCRIPTS.parent / "Cargo.toml").read_text()
        self.crates = leptoskit_sdk.workspace_sdk_crates(manifest)
        self.directory = Path(tempfile.mkdtemp())
        for name in [*self.crates, "leptoskit_cli"]:
            path = self.directory / leptoskit_sdk.crate_path(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(
                "".join(
                    json.dumps({"name": name, "vers": version, "yanked": False}) + "\n"
                    for version in versions
                )
            )


class SyncCommand(unittest.TestCase):
    def run_check(self, index: RepoIndex, branch: dict, *extra: str):
        path = Path(tempfile.mkdtemp()) / "branch.json"
        path.write_text(json.dumps(branch))
        environment = {**os.environ}
        environment.pop("GITHUB_OUTPUT", None)
        return subprocess.run(
            [
                sys.executable,
                str(SCRIPTS / "sync-leptoskit.py"),
                "check",
                "--index",
                str(index.directory),
                "--branch-json",
                str(path),
                *extra,
            ],
            capture_output=True,
            text=True,
            env=environment,
        )

    def test_a_complete_release_is_reported(self):
        target = newer_patch(REPO_PIN)
        result = self.run_check(RepoIndex(REPO_PIN, target), {"open_pr": None, "head_sha": None})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('"needs_update": "true"', result.stdout)
        self.assertIn(f'"target_version": "{target}"', result.stdout)

    def test_an_unpublished_release_is_quiet(self):
        result = self.run_check(RepoIndex("0.4.0"), {"open_pr": None, "head_sha": None})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('"needs_update": "false"', result.stdout)
        self.assertIn(f'"current_version": "{REPO_PIN}"', result.stdout)

    def test_a_human_owned_branch_is_reported_as_blocked(self):
        branch = {
            "open_pr": 9,
            "head_sha": "b" * 40,
            "commits": [
                {
                    "name": "Ifiok Jr.",
                    "email": "ifiok@example.com",
                    "committer_name": "Ifiok Jr.",
                    "committer_email": "ifiok@example.com",
                }
            ],
            "changed_files": ["Cargo.toml"],
            "pinned_version": "0.5.0",
        }
        result = self.run_check(RepoIndex("0.5.0", "0.5.1"), branch)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('"needs_update": "false"', result.stdout)
        self.assertIn('"bot_owned": "false"', result.stdout)


class ExplicitVersion(unittest.TestCase):
    def project(self) -> Path:
        return StagedFiles().project()

    def run_update(self, root: Path, index, *extra: str):
        binary = Path(tempfile.mkdtemp()) / "cargo"
        binary.write_text("#!/bin/sh\nexit 0\n")
        binary.chmod(0o755)
        environment = {**os.environ, "PATH": f"{binary.parent}{os.pathsep}{os.environ['PATH']}"}
        return subprocess.run(
            [
                sys.executable,
                str(SCRIPTS / "update-leptoskit.py"),
                "--root",
                str(root),
                "--index",
                str(index.directory),
                "--no-check",
                *extra,
            ],
            capture_output=True,
            text=True,
            env=environment,
        )

    def test_a_new_line_is_pinned_by_hand(self):
        root = self.project()
        index = Index(**{**complete("0.5.0", "0.5.1"), **complete("0.6.0")})
        result = self.run_update(root, index, "--version", "0.6.0")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(leptoskit_sdk.pinned_version((root / "Cargo.toml").read_text()), "0.6.0")

    def test_an_unpublished_explicit_version_is_refused(self):
        root = self.project()
        index = Index(**complete("0.5.0", "0.5.1"))
        result = self.run_update(root, index, "--version", "0.6.0")
        self.assertEqual(result.returncode, 1)
        self.assertIn("not published for every crate", result.stderr)
        self.assertEqual((root / "Cargo.toml").read_text(), MANIFEST)


if __name__ == "__main__":
    unittest.main()
