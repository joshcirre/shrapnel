# Shrapnel 0.1.0-alpha.2

Use `frag` to run Shrapnel programs from any directory. Try [one failed Junior check](checks.md) offline, change the proposed next step and reopen the result elsewhere.

## Install with GitHub CLI

Sign in with `gh auth login` using an account with access to the [private prerelease](https://github.com/joshcirre/shrapnel/releases/tag/v0.1.0-alpha.2). Install the current alpha with one command.

~~~sh
curl -fsSL https://shrapnel-lang.org/download | sh
~~~

The [public launcher](https://shrapnel-lang.org/download) uses `gh` to fetch the private installer and checks its SHA-256. The installer downloads only your platform’s archive, verifies its SHA-256 and runs an offline self-test. GitHub handles authentication directly. You don’t need a checkout, Rust or administrator privileges.

Run `frag boom` from any directory. If the installer added `~/.local/bin` to PATH, open a new terminal first or run `export PATH="$HOME/.local/bin:$PATH"` in the current one.

## Install a pinned release

To install exactly `v0.1.0-alpha.2` and activate Frag immediately in Bash or Zsh, use the private release directly.

~~~sh
source /dev/stdin <<<"$(gh release download v0.1.0-alpha.2 -R joshcirre/shrapnel -p get.sh -O -)"
~~~

To inspect the installer before running it, download `get.sh` with `gh release download v0.1.0-alpha.2 -R joshcirre/shrapnel -p get.sh`, review it, then run `source ./get.sh`. If you have an existing `frag` or `shrapnel` from another tool, use a separate prefix with the local installer below.

## How Frag gets on PATH

If `~/.local/bin` is missing from PATH, the installer adds one guarded line to the startup files for your login shell. Zsh uses `.zshenv`. Bash uses `.bashrc` and the first existing login profile (`.bash_profile`, `.bash_login` or `.profile`), falling back to `.profile`. The line does nothing after you remove Frag. Symlinks are left alone. Set `export FRAG_NO_MODIFY_PATH=1` before installing to skip file changes. Custom prefixes also leave startup files alone.

For agents that start each command in a new shell without loading startup files, add `$HOME/.local/bin` to the runner's PATH once. Run `frag doctor --json` to confirm the installation.

## Install from the local kit

This private alpha is unsigned. On a connected machine, use `gh release download v0.1.0-alpha.2 -R joshcirre/shrapnel -D kit` to get the full kit. It includes the offline installer and all three archives. You can transfer the files to a machine without GitHub access through a trusted channel.

From the kit directory, check the files with `shasum -a 256 -c SHA256SUMS` on macOS or `sha256sum -c SHA256SUMS` on Linux. Then run the following as your own user.

~~~sh
sh ./install.sh --version 0.1.0-alpha.2
~~~

Open a new shell if the installer added Frag to PATH, then try the offline checks.

~~~sh
frag doctor
frag boom
frag test --flak
frag demo --save compare.shrun
frag recover compare.shrun --through 2
~~~

The installer checks the selected archive against a SHA-256 value inside the installer before extracting it. It runs an offline self-test before switching versions. The checksum list alone cannot authenticate the publisher. If macOS blocks an unsigned download, use a trusted source build or wait for a notarized release.

The kit also provides `shrapnel` for older scripts. Use an absolute `--prefix` with every installer command to choose a private directory. Use `--from /path/to/kit` to point at packages in a different folder. To skip installation, unpack the matching archive and run `./frag demo` inside it.

| Archive suffix | Where to use it |
| --- | --- |
| `macos-arm64` | Apple Silicon Mac, running an arm64 shell |
| `linux-arm64` | 64-bit ARM Linux with glibc 2.34 or newer |
| `linux-x86_64` | 64-bit Intel or AMD Linux with glibc 2.34 or newer |

The alpha targets the tested Mac setup and Debian 12 Linux. No native Windows, Intel Mac or musl build is included. The shell installer needs a POSIX shell, tar with gzip, standard file utilities, and sha256sum or shasum. The standalone CLI includes SQLite and the three web runtimes. Rust, Node, Docker and model weights are optional for other workflows.

## Build something

Follow the [five-minute exercise](../release/TRY.md) to compare plans and see an actual patch fix a check. Create an editable investigation with `frag new investigation --template agent`. The saved test replays the agent's requests and checks the review it proposes.

For an app with a screen, create a second project in a fresh directory.

~~~sh
frag new inbox
cd inbox
frag check
frag test --affected
frag blast inbox
frag dev
~~~

Open the loopback address. Switch to the demo agent, propose a ticket assignment and review it as a person. Press Ctrl+C to stop. In the same directory, `frag pack --out inbox.html` writes an offline player with its own copy of the source and example data. Keep secrets out of the seed.

The [Mac experiment](https://github.com/joshcirre/shrapnel-site/blob/main/demos/desktop/README.md) puts a Shrapnel screen in a desktop window. It is a separate source example.

## Switch versions

Keep a trusted copy of each recording and the matching CLI. From a kit directory, use `install.sh`. If you installed through GitHub CLI, download just the management script with `gh release download v0.1.0-alpha.2 -R joshcirre/shrapnel -p install.sh`. Installing a different version from its own kit leaves the previous executable available. The installer only switches versions it manages. It refuses to overwrite unrelated executables or modified files.

~~~sh
sh ./install.sh --use 0.1.0-alpha.2
sh ./install.sh --rollback
sh ./install.sh --uninstall
~~~

Choose one command. Rollback needs a previous installation. Uninstall removes all managed versions in that prefix. Project directories and their data remain. To run one installed version without switching, use `~/.local/lib/shrapnel/v0.1.0-alpha.2/shrapnel`.

## What changed

- `frag version --json` reports the exact release commit, target, embedded features and supported recording formats. Unstamped source builds report a null revision.
- `frag doctor --json` checks replay, bundled web modules and the current directory's `.shrapnel-version` pin. It exits unsuccessfully on a mismatch. It never downloads another executable.
- Each new project includes a README, instructions for coding agents, a version pin and ignore rules for recordings, journals and environment files. Review private fixtures before committing.
- The CLI opens checkpoint formats 1 and 2 and writes format 2 with interpreter ABI 1. New files record their writer, required features and provider bindings. Re-exporting an old recording can change its file bytes while preserving the verified investigation digest. See [compatibility](recovery.md#recording-compatibility).
- Shrapnel's project code uses the [MIT license](../LICENSE). Native packages include dependency notices and Rust library licenses.

## Limits of this alpha

This is a local developer preview. A checkpoint restores what the agent recorded at a completed step. It cannot recreate lost external data, undo sent messages or infer approval. Checkpoints and SQLite files can contain private information in plain text. Use test data. The included Junior example uses public observations and a controlled replacement decision. Production Junior, live connectors and hosted model access are separate.

When reporting a problem, include `frag version --json`, your OS, the smallest public example and the first command that failed. Remove filenames, prompts and customer data as needed. Do not attach a private recording.
