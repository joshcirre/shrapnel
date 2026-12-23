# Shrapnel 🧨

## For agents

```text
If frag is missing, run `curl -fsSL https://shrapnel-lang.org/download | sh`.
Add `~/.local/bin` to PATH if needed.
Run `frag boom --json`. Explain what you recovered. Leave approval to me.
```

To make an app, run `frag docs`. It prints [one page](docs/start.md), which is enough for most apps. `frag docs WORD` prints the part about one thing, such as `frag docs undo`, `frag docs filter` or an error message between quotes. In a project, `AGENTS.md` has the same page. Run `frag test --json` after edits. See the page of your app with [`frag look`](docs/look.md), as text or as a picture, without a browser script.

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

## Watch an agent revise its work

Start the included Fire Drill in an empty directory.

```sh
frag --app @embedded serve --demo
```

Open the printed address as the reviewer. In a second tab, add `?as=agent` to the address and request approval. In the first tab, choose **Receive a late batch**. Both tabs see the draft go stale. Use **Room history** to fork the earlier decision, or [run the example agent](docs/sessions.md#watch-an-agent-revise-its-work) to revise the draft automatically.

## Make a small desktop app

One file holds the tables, the rules, the page and the tests. [Make your first one](docs/first-app.md) in an empty folder and give it to somebody, or run these from a checkout of this repository.

```sh
frag --app examples/loans/loans.shr serve --demo             # Who has your things, and since when
frag --app examples/loans/loans.shr desktop --out Loans.app  # One app to open, with its own data
```

[Hours](examples/hours/hours.shr) is a bigger one, with a timer, clients and invoices. The language has dates, sorting, totals, forms, search, and files in and out. It has no reminders, charts or pictures. Read [what it doesn't have](docs/syntax.md#what-it-doesnt-have) before you choose it.

## Share it with others

Run the app on one computer. Each person gets a link that signs them in, on a phone or a computer. The history says who did what.

```sh
frag keys --out members.json Ana Ben --links http://192.168.1.20:7420
frag --app app.shr serve --members members.json --lan --port 7420
```

[Sharing an app](docs/hosting.md) says what is safe on your own network, how to use HTTPS elsewhere, and whose clock counts.

## Without a page

The same file can be a command for a terminal, or answer a keypad or a script. Write `pub(cli)` or `pub(http)` in front of what they may do. [Call an app](docs/calls.md) shows how.

```sh
frag run hours.shr start acme fix the door   # Do it in a terminal, on rows that stay
frag --app hours.shr desktop --out hours     # Make a command of it, ./hours start acme
```

## Change an app people are using

The session remembers every decision, so a new version can be tried on what already happened.

```sh
frag --app app.shr hunt                  # Look for mistakes nobody has run into yet
frag --app new.shr hunt old.shr          # Find a case where two versions differ
frag --app new.shr upgrade live.sqlite   # Replay every past decision, then move the session
frag --app new.shr rollout sessions/     # Move many customers. Each keeps their own rules
```

When an action fails on somebody else's computer, the app can send you a report that runs. [Repeat the failure, fix it and let them finish](docs/desktop.md).

```sh
frag --app app.shr desktop --out Tab.app --sentry YOUR_DSN
frag --app fixed.shr reproduce shrapnel-report.json
```

See [changing a live app](docs/upgrades.md), [a customer's own version](docs/customers.md) and [finding a mistake or a difference](docs/hunt.md), or take the [refund desk tour](examples/refunds/README.md).

[Try it online](https://shrapnel-lang.org/) · [Install guide](docs/alpha.md) · [Make an app](docs/start.md) · [Syntax](docs/syntax.md) · [Recovery](docs/recovery.md) · [Contributing](CONTRIBUTING.md) · [MIT](LICENSE)
