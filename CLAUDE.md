# Claude Code

@AGENTS.md

[readme.md](readme.md) covers the product and its targets. This file only adds
the Claude Code setup that `AGENTS.md` does not cover.

## Install the SDK skill

The leptoskit skill is fetched from the SDK commit this workspace pins, never
vendored:

```sh
scripts/leptoskit-skill.sh
```

The script reads the `rev` from `Cargo.toml` and runs
`lk skill install --ref <rev>`. That writes `.claude/skills/leptoskit` and
`.agents/skills/leptoskit`, both ignored by git, so the skill stays out of the
repository and follows the pin. Re-run it after
`scripts/update-leptoskit.py` moves the pin. Never pass `--global`: the skill
belongs to this checkout.

Build `lk` from the same revision as the workspace (see
[the desktop build notes](docs/desktop.md#build-and-run)). A release `lk` can
still fetch the skill with `--ref`, but its commands may not match the pinned
SDK.

## Quant MCP

This file is developer onboarding. It does not register an MCP server or touch
a vault; the end-user Claude Code and Quant MCP quick start is in
[readme.md](readme.md#quick-start-macos).
