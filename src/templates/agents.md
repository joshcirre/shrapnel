# Working on this Shrapnel project

Read `README.md` for this example. The expected CLI version is in `.shrapnel-version`.

- Run `frag doctor --json` to check the install. Run `frag check --json` for the program's types, providers and grants. Run `frag test --json` after each edit.
- Use `frag query --json` to inspect declared permissions and actual calls. Add `--effect NAME` or `--writes TABLE` to narrow the results.
- Edit `app.shr` and the public seed in `app.seed.json`. A neighboring `app.test.json` is a recorded test. It compares each request and the final review. Explain a changed review before updating the fixture.
- Use the indented `app` syntax. A `spark` runs immediately, a `draft` needs shared review and a `fuse` can pause at `<-`. Declare outside work with `signal` and choose a provider with `wire`. Return typed data from a named read. Keep model choices explicit. Use preview providers for draft writes. A provider binding is a name the host must authorize.
- `frag tools` lists operations exposed to agents. A fuse exposed only to the CLI can still run through its host.
- Use fresh paths for exported copies. Keep secrets, real customer data, SQLite history and private recordings out of commits. Never infer approval from a replay.
