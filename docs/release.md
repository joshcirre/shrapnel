# Stage a Shrapnel alpha

[Install the alpha](alpha.md) or [recover the example agent in a browser](https://shrapnel-lang.org/recover/). This page describes the maintainer workflow. The scripts build from a Git commit. Staging never tags a commit, publishes a release or pushes an image.

## Release inputs

1. Pick a fresh prerelease version in `Cargo.toml` and update the lockfile, MCP server version and pinned command in the user guide. Keep `publish = false`. Never replace an archive for a version already shared with testers.
2. Run the [repository checks](../CONTRIBUTING.md#verify). Keep the two original format 1 recordings as compatibility fixtures. A release must reopen both and write format 2 with the same payload digest.
3. Commit the source. The native build helper exports exactly `HEAD` into a temporary directory. It ignores uncommitted edits. The build embeds the full Git revision, platform and interpreter contract. Confirm them with `frag version --json`.

Use Git, Python 3.9+, Rustup, a C toolchain and the pinned Rust version. Linux builders use Docker and Debian 12 to keep the glibc baseline consistent. The CLI distribution embeds the standard Fire Drill workspace, SQLite and the three browser runtimes. Model weights, live credentials, private projects, the website and its fonts stay outside the package.

## Build the three archives

Run the matching command at the repository root on each target. Prefer native runners. On an ARM64 Docker engine, the Intel Linux build uses an ARM-hosted cross-compiler in a disposable Debian container. Docker must be able to run x86-64 executables for the tests. The compiler and guest libraries stay inside the container.

~~~sh
export SHRAPNEL_REVISION="$(git rev-parse HEAD)"
./release/package.sh --build macos-arm64
./release/package.sh --build linux-arm64
./release/package.sh --build linux-x86_64
~~~

Each command runs the Rust tests, builds the distribution, exercises the CLI in a fresh directory with an empty PATH, and writes one archive to `target/packages/`. Copy the three files into one directory at the same commit. A package can also be made from an existing trusted binary using `./release/package.sh --binary PATH --out DIRECTORY` with the matching revision exported. Use the [signing instructions](#optional-signing-for-a-future-distribution) before assembling a signed kit.

The archives have stable file ordering, modes, timestamps and gzip metadata. They contain the executable, build data, walkthrough, MIT license, locked third-party notices and Rust library notices. Repackaging identical inputs should produce identical bytes. Toolchain, SDK and signing differences can change the binary.

## Assemble and check

Use a fresh directory for every attempt. The assembler rejects missing platforms, mixed commits or compatibility contracts, unintended files and modified executables. It reads archives in memory without running their contents.

~~~sh
export SHRAPNEL_REVISION="$(git rev-parse HEAD)"
kit=target/alpha/v0.1.0-alpha.2
python3 -B release/test_kit.py
python3 -B release/kit.py assemble target/packages --out "$kit"
python3 -B release/kit.py verify "$kit"
./tests/install.sh "$kit"
~~~

The installer test runs in a temporary home. Repeat it on each OS and CPU. It covers installation into a path with spaces, a wrong version, tampered input, a conflicting binary, a failed upgrade, version switching, rollback and uninstall. The upgrade fixtures simulate older and broken versions. The current release archive is real. A local stand-in for `gh` exercises the optional `get.sh` installer, including denied access, a damaged archive, repeat installs and startup files. The kit is flat so checksums still match after `gh release download`.

- `manifest.json` records the revision, recording formats, features, exact binary and archive SHA-256 values.
- `install.sh` pins all three archive hashes. The default source is the local kit. Its optional `--download` mode uses GitHub CLI. The public launcher supplies a local archive with `--from`.
- `get.sh` wraps that same installer in a child shell with `--download` and activates Frag in the calling Bash or Zsh session.
- `shrapnel.rb` is ready for review in a future [Homebrew tap](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap). Its URLs point to the assets for the specified GitHub release.
- `SHA256SUMS` covers the archives, both installer scripts, manifest, license, walkthrough and formula. Trust the installer or verify a signature from a separate source before use.

The [manual Actions workflow](../.github/workflows/alpha.yml) builds on three native runners, combines their artifacts and rehearses installation on each. It has read-only repository permissions. A manual dispatch stores unsigned artifacts in GitHub Actions for three days. Skip dispatch for local-only staging.

After publishing an approved prerelease, download and verify the assets without credentials. Update the tag and `install.sh` SHA-256 in `scripts/download.sh` in the private site repository. Deploy the [launcher](https://shrapnel-lang.org/download) and test the README command in a clean home without GitHub CLI. Keep the release assets on GitHub Releases.

## Run without a checkout

Build local images from verified kit contents with Docker Buildx. No registry push occurs. The pinned Debian runtime includes only the CLI package and its notices. The unprivileged default command runs the demo. For a live application with examples use the [source Dockerfile](../Dockerfile) instead.

~~~sh
python3 -B release/kit.py image "$kit" --platform linux-arm64
python3 -B release/kit.py image "$kit" --platform linux-x86_64
export SHRAPNEL_IMAGE=shrapnel:0.1.0-alpha.2-linux-arm64
docker run --rm --read-only --network none "$SHRAPNEL_IMAGE" demo --json
./tests/portable.sh
./integrations/junior/verify-portable.sh
~~~

Select the native image for the host. The last two tests use Node and a local Rust toolchain. The Junior test also needs `workerd` on PATH or `WORKERD_BIN`. They verify native-to-Linux handoff, pending approval, a portable site and the same saved decision inside a local Worker. They do not deploy a service.

## Optional signing for a future distribution

Leave this section out of unsigned builds. Keep keys and profiles outside the project. The [macOS helper](../release/sign-macos.sh) operates on a new copy. Code signing requests a secure timestamp from Apple. The separate notarization step uploads a ZIP to Apple. Run these steps only for an authorized release with a Developer ID Application identity and a configured [notarytool profile](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

~~~sh
export SHRAPNEL_REVISION="$(git rev-parse HEAD)"
./frag dist
./release/sign-macos.sh sign target/dist/frag target/signed "$DEVELOPER_ID"
./release/sign-macos.sh verify target/signed/frag
./release/sign-macos.sh submit-to-apple target/signed/frag "$NOTARY_PROFILE"
./release/package.sh --binary target/signed/frag --developer-id --out target/signed-packages
~~~

Use a clean checkout for the direct build. Retain the accepted Apple submission ID. A verified Developer ID signature alone does not establish notarization. Combine this archive with the two same-revision Linux archives and rerun assembly in a fresh directory. Test the resulting download under Gatekeeper on a clean Mac. Distribute the desktop experiment separately only after its own review and signing.

For the final kit, use OpenSSH with a release key and a separate trusted `allowed_signers` file. Use a fixture key to test the process on disposable data. Never bundle private keys or accept a new trusted identity from the archive itself.

~~~sh
./release/checksums.sh sign "$kit" "$RELEASE_KEY"
./release/checksums.sh verify "$kit" "$ALLOWED_SIGNERS" "$RELEASE_IDENTITY"
~~~

The detached signature covers `SHA256SUMS` under the `shrapnel-release` namespace. Any change to an archive or the installer requires a new kit and signature. Verification checks the signer first and then all listed files.

## Public release gate

Before announcing a release, confirm repository access, independently verify the artifacts on clean native hosts and review dependency notices. Publish a GitHub prerelease only after explicit approval. Include the commit, support matrix, known limits, archive hashes, signature and verification instructions. Check [release integrity](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/verify-release-integrity), then retest the exact downloads and the tap before sharing install commands. Never ask testers to bypass Gatekeeper.

For a usability trial, give five engineers the [walkthrough](../release/TRY.md). See whether four can recover the investigation and save a different plan within five minutes without assistance. Requiring a credential, repeating a recorded model call or silently carrying an approval counts as a failure.
