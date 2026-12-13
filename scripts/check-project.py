#!/usr/bin/env python3
"""Check that every Quant target belongs to one application and Cargo workspace."""

import re
import subprocess
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

import leptoskit_sdk


def main():
    root = Path(__file__).resolve().parent.parent
    tracked = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard"], cwd=root, text=True
    ).splitlines()
    paths = {path for path in tracked if (root / path).is_file()}
    assert {p for p in paths if Path(p).name == "leptoskit.toml"} == {"leptoskit.toml"}
    assert {p for p in paths if Path(p).name == "Cargo.lock"} == {"Cargo.lock"}
    assert "leptoskit.workspace.toml" not in paths
    for path in sorted(paths):
        if path.startswith("platforms/") and Path(path).suffix in {".xml", ".plist"}:
            ET.fromstring((root / path).read_text())
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    root_publish = manifest["workspace"]["package"].get("publish")
    assert root_publish is False, f"[workspace.package] publish must be false: Cargo.toml ({root_publish!r})"
    packages = {}
    for path in paths:
        if Path(path).name != "Cargo.toml" or path == "Cargo.toml":
            continue
        member = tomllib.loads((root / path).read_text())
        assert "workspace" not in member, f"Nested workspace: {path}"
        publish = member["package"].get("publish")
        assert publish is False or publish == {"workspace": True}, (
            f"Package must not be publishable, so it needs publish.workspace = true: {path}"
        )
        packages[member["package"]["name"]] = Path(path).parent
        if path.startswith("platforms/"):
            crate_types = member.get("lib", {}).get("crate-type", [])
            assert "staticlib" in crate_types, f"Platform host must build staticlib: {path}"
    config = tomllib.loads((root / "leptoskit.toml").read_text())
    for frontend in config["frontends"].values():
        assert frontend["package"] in packages
        if "server_package" in frontend:
            assert frontend["server_package"] in packages
        for directory in frontend.get("inputs", {}).values():
            assert not Path(directory).is_absolute() and ".." not in Path(directory).parts
    for name, target in config["targets"].items():
        if "frontend" in target:
            assert target["frontend"] in config["frontends"]
        if "build" in target and "server_package" in target["build"]:
            assert target["build"]["server_package"] in packages
        if target.get("frontend") == "app" and "build" in target:
            assets = target["build"].get("inputs", {}).get("assets")
            assert assets == "assets/app", (
                f"Target {name} overrides [build] without preserving assets/app: {assets!r}"
            )
    # One SDK, one published release, one source. A second source (a Git pin, a
    # path, or a `[patch]`) would put two runtimes in the tree.
    dependencies = manifest["workspace"]["dependencies"]
    sdk = {
        name: value
        for name, value in dependencies.items()
        if name == "leptoskit" or name.startswith("leptoskit_")
    }
    assert sdk, "The workspace declares no Leptoskit crates"
    for name, value in sdk.items():
        assert isinstance(value, dict), f"{name} must be a table with an exact version"
        for field in ("git", "path", "rev", "branch", "tag"):
            assert field not in value, f"{name} must come from crates.io, not {field}: {value!r}"
        assert re.fullmatch(r"=\d+\.\d+\.\d+", value.get("version", "")), (
            f"{name} must pin an exact published version: {value!r}"
        )
    versions = {value["version"] for value in sdk.values()}
    assert len(versions) == 1, f"SDK pins disagree: {sorted(versions)}"
    patched = manifest.get("patch", {}).get("crates-io", {})
    assert not set(patched) & set(sdk), (
        f"The SDK must not be patched away from crates.io: {sorted(set(patched) & set(sdk))}"
    )
    version = leptoskit_sdk.pinned_version((root / "Cargo.toml").read_text())
    for path in paths:
        if Path(path).name != "Cargo.toml" or not path.startswith("crates/"):
            continue
        member = tomllib.loads((root / path).read_text())
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, value in member.get(section, {}).items():
                if isinstance(value, dict) and "git" in value and "leptoskit" in value["git"]:
                    raise AssertionError(f"{path} pins the SDK from Git: {name}")
    # The CLI a deployment builds is the release the app compiles against. The
    # root Dockerfile is LeptosKit Cloud's copy of the relay's, so it is the
    # relay's ARG that has to match.
    for name in ("landing", "relay"):
        docker = (root / "deploy" / name / "Dockerfile").read_text()
        assert leptoskit_sdk.dockerfile_version(docker) == version, (
            f"deploy/{name}/Dockerfile installs a different CLI version"
        )
        assert "cargo install --git" not in docker, (
            f"deploy/{name}/Dockerfile must install the published CLI, not a Git revision"
        )
    for managed in leptoskit_sdk.MANAGED_FILES:
        assert (root / managed).is_file(), f"Managed SDK file is missing: {managed}"
    # A local checkout is patched over every crate the workspace declares, or a
    # `LEPTOSKIT_SDK` build silently mixes a local crate with published ones.
    local = (root / "scripts" / "local-sdk.sh").read_text()
    patched_local = set(re.findall(r"leptoskit[a-z0-9_]*", local.split("for crate in", 1)[1].split("; do", 1)[0]))
    assert set(sdk) <= patched_local, (
        f"scripts/local-sdk.sh does not patch: {sorted(set(sdk) - patched_local)}"
    )
    # LeptosKit Cloud builds only the root Dockerfile: it is the relay's.
    assert (root / "Dockerfile").read_text() == (root / "deploy" / "relay" / "Dockerfile").read_text(), (
        "Dockerfile must be a copy of deploy/relay/Dockerfile: cp deploy/relay/Dockerfile Dockerfile"
    )
    print(
        f"One application, {len(packages)} Cargo packages, {len(config['targets'])} named "
        f"targets; SDK {version} from crates.io ({len(sdk)} crates)."
    )


if __name__ == "__main__":
    main()
