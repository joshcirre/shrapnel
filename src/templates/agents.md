# Working on this Shrapnel project

Read `README.md` for this example. The expected CLI version is in `.shrapnel-version`.

- Run `shrapnel doctor --json` to check the install. Run `shrapnel check` for the program's types, providers and grants. Run `shrapnel test --json` after each edit.
- Edit `app.shr` and the public seed in `app.seed.json`. A neighboring `app.test.json` is a recorded test. It compares each request and the final review. Explain a changed review before updating the fixture.
- Declare outside work as effects. Return typed data from a named read. Keep model choices explicit. Use preview providers for draft writes. A provider binding is a name the host must authorize.
- `shrapnel tools` lists actions exposed to agents. A workflow exposed only to the CLI can still run through its host.
- Use fresh paths for exported copies. Keep secrets, real customer data, SQLite history and private recordings out of commits. Never infer approval from a replay.
