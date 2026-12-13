# Claude Code

@AGENTS.md

[readme.md](readme.md) covers the product and its targets. This file only adds
the Claude Code setup that `AGENTS.md` does not cover.

## Install the SDK skill

The leptoskit skill ships inside the published CLI, never vendored:

```sh
scripts/leptoskit-skill.sh
```

The script reads the exact release `Cargo.toml` pins, refuses a different
installed `lk`, and runs `lk skill install`. That writes
`.claude/skills/leptoskit` and `.agents/skills/leptoskit`, both ignored by git,
so the skill stays out of the repository and follows the pin. Re-run it after
`scripts/update-leptoskit.py` moves the pin. Never pass `--global`: the skill
belongs to this checkout.

Install `lk` from the same published release as the workspace (see
[the desktop build notes](docs/desktop.md#build-and-run)). An older `lk` may
not match the pinned SDK's commands or generated host sources.

## Quant MCP

This file is developer onboarding. It does not register an MCP server or touch
a vault; the end-user Claude Code and Quant MCP quick start is in
[readme.md](readme.md#quick-start-macos).
