# Shrapnel 🧨

## For agents

```text
If frag is missing, follow "Install once" in `gh repo view joshcirre/shrapnel`.
Run `frag boom --json`. Explain what you recovered. Leave approval to me.
```

In a project, read `AGENTS.md` and run `frag test --json` after edits.

## Install once

Shrapnel is a language for resumable agents. **Frag** runs `.shr` programs and restores `.shrun` checkpoints.

Sign in to [GitHub CLI](https://cli.github.com/) with repo access. Run this in Bash or Zsh.

```sh
source /dev/stdin <<<"$(gh release download v0.1.0-alpha.2 -R joshcirre/shrapnel -p get.sh -O -)"
```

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

[Try it online](https://shrapnel-lang.pages.dev/) · [Install guide](docs/alpha.md) · [Syntax](docs/syntax.md) · [Recovery](docs/recovery.md) · [Contributing](CONTRIBUTING.md) · [MIT](LICENSE)
