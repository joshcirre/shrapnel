# Working on this Shrapnel project

`README.md` says what this example does. The expected CLI version is in `.shrapnel-version`, and `frag doctor --json` checks the install.

- Edit `app.shr`, and the rows that it starts with in `app.seed.json`. Run `frag test --json` after each edit. A neighboring `app.test.json` is a recorded test. It compares each request and the final review. Explain a changed review before you update it.
- `frag query --json` lists what each part of the program reads, writes and calls. Add `--effect NAME` or `--writes TABLE` for less. `frag tools` lists what an agent can call. A fuse exposed only to the CLI can still run through its host.
- A `spark` runs immediately, a `draft` needs shared review and a `fuse` can pause at `<-`. Declare outside work with `signal` and choose a provider with `wire`. Use preview providers for draft writes. A provider binding is a name that the host must authorize. `frag docs fuse` has more.
- Use fresh paths for exported copies. Keep secrets, real customer data, SQLite history and private recordings out of commits. Never infer approval from a replay.

The rest is what `frag docs` prints.

