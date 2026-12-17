# Shrapnel 🧨

## For agents

```text
If frag is missing, run `curl -fsSL https://shrapnel-lang.org/download | sh`.
Add `~/.local/bin` to PATH if needed.
Run `frag boom --json`. Explain what you recovered. Leave approval to me.
```

In a project, read `AGENTS.md` and run `frag test --json` after edits.

## Install once

Shrapnel is a language for resumable agents. **Frag** runs `.shr` programs and restores `.shrun` checkpoints.

The unsigned alpha runs on Apple Silicon Macs and Linux (arm64 or x86-64, glibc 2.34+).

```sh
curl -fsSL https://shrapnel-lang.org/download | sh
```

Open a new terminal if prompted.

## Try it anywhere

```sh
frag boom
```

Frag rebuilds a missing shard, reuses two model replies and waits for your review. The demo runs offline.

```sh
frag new my-agent --template agent
cd my-agent
frag test
```

[Try it online](https://shrapnel-lang.org/) · [Install guide](docs/alpha.md) · [Syntax](docs/syntax.md) · [Recovery](docs/recovery.md) · [Contributing](CONTRIBUTING.md) · [MIT](LICENSE)
