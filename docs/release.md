# Shrapnel developer preview

The first release should let someone prove one thing. An agent started a repair on one machine. You can finish reviewing exactly that repair on another machine, without running the model again.

## Try the source preview now

[Recover Junior in a browser](https://shrapnel-lang.pages.dev/), then repeat it in a local checkout. With Rustup and a C toolchain, these commands build the CLI, inspect the included checkpoint and create a new SQLite workspace.

~~~sh
./shr recover --demo
./shr recover --demo --out review.sqlite
./shr --app review.sqlite replay 1
~~~

With Node 22.14 or later, run `node examples/recover.mjs` to reproduce the failing and passing checks. A new model or Docker installation is unnecessary. For a fresh local repair, see [Run Junior on your own files](recovery.md#run-junior-on-your-own-files).

## Stage an unsigned archive

Run from the repository root on the target system. The [script](../release/package.sh) tests the staged executable with an empty PATH and produces an archive and a SHA-256 sidecar under `target/release-preview/`. The archive includes the CLI and a [short walkthrough](../release/TRY.md). It contains no user checkpoint, model weights, tokens or project checkout. The built-in public example travels inside the CLI.

~~~sh
./shr dist
node --test tests/standalone.mjs
./release/package.sh
(cd target/release-preview && shasum -a 256 -c *.sha256)
~~~

On Linux, use `sha256sum -c *.sha256` where `shasum` is unavailable. This is local staging. The script never creates tags, uploads packages or changes a registry. Paths and commands inside the walkthrough use `./shrapnel` in place of the source wrapper `./shr`.

## Before publishing binaries

1. Pick a release commit and a license for redistribution. Check the notices for the dependencies and fonts. Keep the model install separate and opt-in.
2. Run [the repository checks](../README.md#verify) from a clean checkout. Verify the published example, with the digest recorded in [the guide](recovery.md#reopen-the-public-example), in a clean directory on each target. Include the [network-disabled Linux test](../tests/portable.sh).
3. Stage native builds for each tested target. Start with Apple Silicon and Linux arm64. Add Linux x86-64 after testing the same recovery on an x86-64 runner. Document the supported OS versions and the runtime dependencies for the actual binaries.
4. Sign the artifacts and checksum list, notarize the macOS distribution and check the downloaded archives on clean machines. Publish a GitHub **prerelease** with the exact commit, platform list, checksum instructions, format version and limitations. Keep `publish = false` until a library API is intentional.
5. The CLI comes first. Keep the [Junior plugin](../integrations/junior/README.md) and [MCP server](../integrations/mcp/README.md) as opt-in source integrations until their input and output contracts stabilize.

## What to show

Record one take. Run the failing test. Ask Junior for a patch. Stop the agent before approval. Remove its disposable workspace. Hand only the saved file to an offline second machine, restore the review, inspect the original diagnosis and approve on the copy. Show the same test passing. Keep the original checkout open beside it.

Measure whether people can do this with their own files. A useful first trial is five engineers outside the project, each with a small failing test. Ask them to restore a review on another machine and report how long it took, whether the proposal matched and whether they needed help. Count a repeated completed model request, a carried approval or a changed original checkout as a failure. Use their findings to choose the next runtime work.
