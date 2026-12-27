# Shrapnel 0.1.0-alpha.8

Use `frag` to run Shrapnel programs from any directory. Try [one failed Junior check](checks.md) offline, change the proposed next step and reopen the result elsewhere.

## Install Frag

The [current alpha](https://github.com/joshcirre/shrapnel/releases/tag/v0.1.0-alpha.8) runs on Apple Silicon Macs and Linux (arm64 or x86-64, glibc 2.34+). The packages are unsigned.

~~~sh
curl -fsSL https://shrapnel-lang.org/download | sh
~~~

The [launcher](https://shrapnel-lang.org/download) fetches the installer from GitHub Releases, checks its SHA-256 and downloads only your platform’s archive. The installer verifies the archive and runs an offline self-test. You don’t need a GitHub account, GitHub CLI, Rust or administrator privileges.

Run `frag boom` from any directory. If the installer added `~/.local/bin` to PATH, open a new terminal first or run `export PATH="$HOME/.local/bin:$PATH"` in the current one.

## Install a pinned release

For `v0.1.0-alpha.8`, save [install.sh](https://github.com/joshcirre/shrapnel/releases/download/v0.1.0-alpha.8/install.sh) and [your platform’s archive](#install-from-the-local-kit) in the same empty directory. Leave the archive compressed. Check the installer with `shasum -a 256 install.sh` on macOS or `sha256sum install.sh` on Linux. Compare the result with the installer SHA-256 in the [release notes](https://github.com/joshcirre/shrapnel/releases/tag/v0.1.0-alpha.8).

~~~sh
sh ./install.sh --version 0.1.0-alpha.8
~~~

If you have an existing `frag` or `shrapnel` from another tool, use a separate `--prefix` as described below.

## How Frag gets on PATH

If `~/.local/bin` is missing from PATH, the installer adds one guarded line to the startup files for your login shell. Zsh uses `.zshenv`. Bash uses `.bashrc` and the first existing login profile (`.bash_profile`, `.bash_login` or `.profile`), falling back to `.profile`. The line does nothing after you remove Frag. Symlinks are left alone. Set `export FRAG_NO_MODIFY_PATH=1` before installing to skip file changes. Custom prefixes also leave startup files alone.

For agents that start each command in a new shell without loading startup files, add `$HOME/.local/bin` to the runner's PATH once. Run `frag doctor --json` to confirm the installation.

## Install from the local kit

For an offline install, transfer the [pinned installer](#install-a-pinned-release) and one archive through a trusted channel.

| Archive | Where to use it |
| --- | --- |
| [macos-arm64](https://github.com/joshcirre/shrapnel/releases/download/v0.1.0-alpha.8/shrapnel-v0.1.0-alpha.8-macos-arm64.tar.gz) | Apple Silicon Mac, running an arm64 shell |
| [linux-arm64](https://github.com/joshcirre/shrapnel/releases/download/v0.1.0-alpha.8/shrapnel-v0.1.0-alpha.8-linux-arm64.tar.gz) | 64-bit ARM Linux with glibc 2.34 or newer |
| [linux-x86_64](https://github.com/joshcirre/shrapnel/releases/download/v0.1.0-alpha.8/shrapnel-v0.1.0-alpha.8-linux-x86_64.tar.gz) | 64-bit Intel or AMD Linux with glibc 2.34 or newer |

For the full kit, download all ten [release assets](https://github.com/joshcirre/shrapnel/releases/tag/v0.1.0-alpha.8) or use `gh release download v0.1.0-alpha.8 -R joshcirre/shrapnel -D kit` if you already use GitHub CLI. From the full kit directory, check the files with `shasum -a 256 -c SHA256SUMS` on macOS or `sha256sum -c SHA256SUMS` on Linux. Then run the following as your own user.

~~~sh
sh ./install.sh --version 0.1.0-alpha.8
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

The alpha targets the tested Mac setup and Debian 12 Linux. No native Windows, Intel Mac or musl build is included. The shell installer needs a POSIX shell, tar with gzip, standard file utilities, and sha256sum or shasum. The standalone CLI includes SQLite and the three web runtimes. Rust, Node, Docker and model weights are optional for other workflows.

## Build something

Follow the [five-minute exercise](../release/TRY.md) to compare plans and see an actual patch fix a check. Create an editable investigation with `frag new investigation --template agent`. The saved test replays the agent's requests and checks the review it proposes.

For an app of your own, run `frag docs`. It prints [one page](start.md) that has all of it. For an app to look at first, create a second project in a fresh directory.

~~~sh
frag new inbox
cd inbox
frag check
frag test --affected
frag blast inbox
frag dev
~~~

Open the loopback address. Switch to the demo agent, propose a ticket assignment and review it as a person. Press Ctrl+C to stop. In the same directory, `frag pack --out inbox.html` writes an offline player with its own copy of the source and example data. Keep secrets out of the seed.

## Switch versions

Keep a trusted copy of each recording and the matching CLI. Use `install.sh` from your kit or [download and verify the pinned installer](#install-a-pinned-release). Installing a different version from its own kit leaves the previous executable available. The installer only switches versions it manages. It refuses to overwrite unrelated executables or modified files.

~~~sh
sh ./install.sh --use 0.1.0-alpha.8
sh ./install.sh --rollback
sh ./install.sh --uninstall
~~~

Choose one command. Rollback needs a previous installation. Uninstall removes all managed versions in that prefix. Project directories and their data remain. To run one installed version without switching, use `~/.local/lib/shrapnel/v0.1.0-alpha.8/shrapnel`.

## What changed in alpha.8

- **[An upgrade in one step](upgrades.md#in-one-step).** `frag serve --upgrade` and `frag upgrade SESSION --if-safe` move the rows to the new program if every past decision stays as it was. Otherwise nothing moves, and the report says what to look at.
- **[Sums by several columns](syntax.md#what-it-doesnt-have)**, as in `payments.sum(cents, month: month, category: kind.id)`, only go through the rows that fit all of them. A table of months by categories takes a fraction of the steps.
- **[The same form twice](syntax.md#fields-of-a-form)** may differ in its `detail` or `confirm`. A page with a day once with and once without its year used to fail for everybody.
- **[What a program may rely on](sessions.md#reviewer-and-browser-protocol).** An `offer` goes back as it came, and an entry in `unfinished` has the one of its choice.

## What changed in alpha.7

- **A model that gives no answer.** With `serve --answer`, the page says that there is no answer yet, or why the app turned one away, and has an **Ask again** button. See [A model that answers](hosting.md#a-model-that-answers).
- **From an example to real people.** Example rows go in `app.demo.json`, which only `serve --demo` and `frag look` open. A new session says which rows it begins with, and a changed seed file no longer stops a session that began. See [Before real people use it](hosting.md#before-real-people-use-it).
- **`undo` in a terminal leaves the page alone.** It says what was done on the page, and `undo --page` takes that back anyway. This is a change: it used to take back both. The history says what came from a terminal. See [what it prints](calls.md#what-it-prints-and-how-it-ends).
- **`final fuse`** can't be taken back by whoever started it.
- **Long lines.** A line further in that begins with an operator goes on with the one above it.
- **Clearer messages** for a title after the name of an app, and for the table that a fuse needs.

## What changed in alpha.6

- **[`notify`](syntax.md#tell-somebody)** tells people what a page wants them to know when they aren't looking. An open page shows a notification, a packaged app tells its own person, and [`frag serve --notify`](hosting.md#tell-people-who-arent-there) hands it to a command for everybody else. Drills check it with `expect notifies`.
- **[A number on every failure](desktop.md#from-a-session).** The page, the answer to a call and `frag serve` say it, as in "attempt 3". `frag report SESSION.sqlite 3` shows what happened. Postgres and Workers have no numbers.
- **A failure becomes a test.** `frag reproduce` ends with a drill to paste into the app, which fails until the mistake is gone. For that, a drill can [begin with its own rows](syntax.md#what-a-drill-starts-from): `given loans(item: "Dune", …)`.
- **[`frag check` tries actions as somebody else](calls.md#whose-row-it-is).** It warns if only one person's page has a button, and anybody with a key can call its action.

## What changed in alpha.5

- **[A fuse on a page](syntax.md#a-fuse-on-a-page).** A button starts it, the page shows what is waiting, and a person answers there. A yes only counts for exactly what was asked. With [`frag serve --answer`](hosting.md#a-model-that-answers), a command answers for a model.
- **`frag docs`** prints one page with what most apps need, and `frag docs WORD` the part about a word, also by what other languages call it. `frag guide` is the same command now, so its topics are words, such as `frag guide drills`.
- **[`frag look`](look.md)** shows a page in the terminal and presses its buttons, so an agent can see an app without a browser.
- **[`frag run`](calls.md)** calls an app from a terminal, and `pub(http)` lets a device or a script call it. A JSON number for a `Text` becomes its digits.
- **[Keys and links](hosting.md)** for each person. `me()` is whoever acts, and everybody has a page of their own.
- **Shorter code.** Only what an action writes goes in `needs`. `clients.get(id).name` needs no `let`, and `find` looks up a row by its columns. `final` marks what can't be undone.
- **An `always` can read tables and call functions**, and a drill for a fuse can use loops, days and `expect fn(…) == value`.

## What changed in alpha.4

- **Fuse drills** test resumable `fuse` workflows in memory with `start`/`cli`, `reply`, `approve`/`reject`, `crash` (replay equivalence), `expect waiting`/`emits`/`failed`/`denied`/`done` — even without a `page`.
- **App-wide `always` invariants** check cross-action safety properties after every committed drill step, every `frag hunt` state, and `frag upgrade` rehearsal (`broken_invariants`) without changing program fingerprints.
- **`frag hunt` explores fuses** (typed signal reply branches, approvals, crash/replay checks, `always` invariants, and pasteable fuse drills) and reports single-version `never_reached` rules.
- **`frag guide [topic]`** has the docs for the syntax, fuses, drills, `hunt` and upgrades inside the binary.
- **Machine-actionable CLI DX:** stable diagnostic `code` + structured `suggestion` fields and explainable `frag test --affected --list`, `--explain`, `--failed`, and `--slowest N`.

## What changed in alpha.3

- [Watch an agent revise a draft](sessions.md#watch-an-agent-revise-its-work) when a third customer reports a problem. Fork the room before the report and compare the two drafts. Local servers and generated Cloudflare Workers can stream committed updates over WebSockets. Approval still requires a separate request.
- [Replay a timed room](../integrations/realtime/README.md) with one participant’s inputs changed. The optional plugin is available in the source checkout.
- Shrapnel checks integer multiplication and division for overflow and rejects division by zero.

## Included in the alpha

- `frag version --json` reports the exact release commit, target, embedded features and supported recording formats. Unstamped source builds report a null revision.
- `frag doctor --json` checks replay, bundled web modules and the current directory's `.shrapnel-version` pin. It exits unsuccessfully on a mismatch. It never downloads another executable.
- Each new project includes a README, instructions for coding agents, a version pin and ignore rules for recordings, journals and environment files. Review private fixtures before committing.
- The CLI opens checkpoint formats 1 and 2 and writes format 2 with interpreter ABI 1. New files record their writer, required features and provider bindings. Re-exporting an old recording can change its file bytes while preserving the verified investigation digest. See [compatibility](recovery.md#recording-compatibility).
- Shrapnel's project code uses the [MIT license](../LICENSE). Native packages include dependency notices and Rust library licenses.

## Limits of this alpha

This is a local developer preview. A checkpoint restores what the agent recorded at a completed step. It cannot recreate lost external data, undo sent messages or infer approval. Checkpoints and SQLite files can contain private information in plain text. Use test data. The included Junior example uses public observations and a controlled replacement decision. Production Junior, live connectors and hosted model access are separate.

When reporting a problem, include `frag version --json`, your OS, the smallest public example and the first command that failed. Remove filenames, prompts and customer data as needed. Do not attach a private recording.
