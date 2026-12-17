# Interpreter performance

**A three-decision Fire Drill checkout went from 46.9 to 27.9 µs on an Apple M5 Max.** That is 41% less time. Across eight native workloads, median elapsed time fell by 23.5–62.0%. These measurements cover the compiler and interpreter. A live model, network calls or durable storage can still dominate an application's response time.

This compares the [prior interpreter](https://github.com/joshcirre/shrapnel/commit/43006006ed3042935c184eb717ec7a8c3bb0d47f) with [the optimized implementation](https://github.com/joshcirre/shrapnel/commit/3763b450f23d92ba345a1cbb6b9a42418d10e8b0). Both revisions already have the playable cube and checkout comparison. The measurements used Rust 1.100.0, Node 26.14.0 and macOS on arm64.

## Native release

| Operation | Before (µs) | After (µs) | Less time |
| --- | ---: | ---: | ---: |
| Compile the checkout source | 92.475 | 68.037 | 26.4% |
| Read one row in a 1,000-row table | 0.931 | 0.712 | 23.5% |
| Plan one edit in a 1,000-row table | 0.994 | 0.753 | 24.2% |
| Play three checkout decisions and summarize | 46.909 | 27.884 | 40.6% |
| Replay 100 rollout decisions | 657.807 | 359.318 | 45.4% |
| Build 1,000 buttons | 343.184 | 261.902 | 23.7% |
| Count 1,000 rows and edit one | 2.898 | 2.067 | 28.7% |
| Read 3,000 local variables | 759.401 | 288.835 | 62.0% |

[Native samples](../bench/runtime/native.json) · [Rust harness](../examples/measure.rs)

Each of the 40 paired native measurements (eight workloads × five rounds) cleared the 10% target. The smallest reduction was 11.69% in one round building 1,000 buttons. The table reports the change between medians, so it describes typical performance on this machine.

Three changes removed repeated work.

- **Reading a row.** A local name can refer to the exact record version read by the program. Reading a field no longer builds a map of every field. A later write leaves the earlier value intact. Small scopes use a stack. Larger generated programs get a name index after 64 bindings, so the thousandth lookup stays cheap.
- **Playing a run.** A private run moves its working state between decisions. Browser playback borrows existing answers and collects only the next wait and preview effects. Shared sessions still record the reads, versions, answers and effects they need to validate changes. Both paths use the same action, grant and reply checks.
- **Compiling source.** Nested blocks borrow the enclosing type scope until a declaration extends it. The lexer handles common ASCII whitespace directly, retains Unicode whitespace support and avoids checking identifier bytes twice. Raw module names still get the full check.

## Revising an agent proposal

The [benchmark](../examples/revisions.rs) simulates an agent revising a proposal 150 times. Each revision counted affected customers across 1,000 rows. The timer covers the in-memory journal, including evidence hashing. It excludes process launch, constructing the fixture and checking three historical reviews afterward.

On this Mac, elapsed time dropped from 46.944 to 23.198 ms (50.6% less). All ten processes produced the same final digest. The RustCrypto `sha2` dependency now uses version 0.11, which can select the Arm SHA-256 instructions on supported CPUs. The previous build used the portable implementation on this machine. CPUs with different features may see a smaller gain. The serialized evidence and digest format are unchanged. [Journal timings and hashes](../bench/runtime/journal.json)

## Browser interpreter

The [browser harness](../bench/browser.mjs) loads the same site manifest and generated runtime interface for both revisions. It uses the actual import-free Wasm binaries in offline pages and checks that every case returns the same result. Each timed call includes the browser bridge, JSON encoding and decoding, and the interpreter. The last row creates a fresh, isolated Wasm instance for each edit. The other rows reuse initialized instances.

**Time saved per operation.** Negative numbers mean that the new version took longer.

| Operation | Chromium | WebKit | Firefox | Chromium, both size-optimized |
| --- | ---: | ---: | ---: | ---: |
| Replay three recorded replies | 54.5% | 55.9% | 50.0% | 32.1% |
| Change the last reply and review the new draft | 52.8% | 51.4% | 46.0% | 24.4% |
| Fork an order at the payment timeout | 45.0% | 40.4% | 35.0% | 18.1% |
| Play eight notes through the agent interface | 48.5% | 42.7% | 37.0% | 25.0% |
| Check the order program in a fresh instance | 16.3% | -9.7% | 18.7% | 16.0% |

The default `web` profile changed from `opt-level = "s"` to `2`. The site interpreter grew from 664,280 to 761,785 bytes, or from 207,117 to 263,038 bytes with Node's default DEFLATE settings. The extra 55,921 compressed bytes buy faster repeat execution. For a smaller artifact use `CARGO_PROFILE_WEB_OPT_LEVEL=s ./frag dist`. The last column isolates the interpreter changes with that setting on both versions. Actual transfer size depends on the host.

The fresh WebKit editor check took 484 µs before and 531 µs after. A [second run](../bench/runtime/webkit-check.json) targeting 96 ms batches measured 602 → 617 µs. Fresh checks include WebAssembly instance setup. The editor gives each check its own isolated instance. These results do not establish a speedup for that path.

[Chromium 160](../bench/runtime/chromium.json) · [WebKit 27.2](../bench/runtime/webkit.json) · [Firefox 162](../bench/runtime/firefox.json) · [Matched size profile](../bench/runtime/matched.json)

## Check a time budget

Run the [checker](../bench/check.mjs) against the recorded samples with Node. It reads the saved measurements offline. To check your own build, run the comparison below first and substitute your files from `target/`.

```sh
node bench/check.mjs --each bench/runtime/native.json bench/runtime/journal.json
node bench/check.mjs --min=10 bench/runtime/chromium.json bench/runtime/firefox.json
node bench/check.mjs --min=10 bench/runtime/webkit.json
```

Each workload has to meet the target individually. The default requires a 10% drop between the two medians. `--each` also tests every paired round. `--min=0` checks for regressions. The checker exits with `1` on a missed target and `2` for invalid input. The WebKit command above intentionally reports the slower editor check and exits with `1`.

## Reproduce this comparison

The comparison scripts archive the baseline in a temporary directory, compile both versions with the same toolchain and use the same inputs. Run in a Git clone with both commits available. Use `3763b45` for the original experiment or run from your current checkout to measure newer changes. Install Rust with the `wasm32-unknown-unknown` target, a C toolchain, Node and tar. The [fixed browser inputs](../bench/fixtures/browser.json) hold only the replay, checkout and instrument cases used for timing. The journal test uses BSD or GNU `/usr/bin/time`.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
base=43006006ed3042935c184eb717ec7a8c3bb0d47f
npm ci --prefix tests/browser
npm run browsers --prefix tests/browser
mkdir -p target
node bench/compare.mjs "$base" > target/native.json
node bench/history.mjs "$base" > target/journal.json
export MIN_BATCH_MS=24
node bench/browser.mjs "$base" > target/chromium.json
BROWSER=webkit node bench/browser.mjs "$base" > target/webkit.json
BROWSER=firefox node bench/browser.mjs "$base" > target/firefox.json
BROWSER=webkit MIN_BATCH_MS=96 ONLY_CASE=check node bench/browser.mjs "$base" > target/webkit-check.json
CARGO_PROFILE_WEB_OPT_LEVEL=s node bench/browser.mjs "$base" > target/matched.json
```

Run on a quiet machine. Each comparison alternates which version runs first over five rounds. The interpreter tests choose batch sizes during warmup, targeting at least 8 ms natively and 24 ms in browsers. The tables use the median of five round medians, each taken over 31 batch means. The JSON preserves each round median in nanoseconds per operation. The journal comparison reports the median of five fresh processes per version, with elapsed time in microseconds and peak resident memory in bytes. A 10% reduction requires `after_ns <= 0.9 × before_ns` for that case. Check each workload independently.

Timing excludes toolchain builds, downloads, one-time Wasm compilation, drawing, input latency, disk access and model inference. The [on-device benchmark](https://shrapnel-lang.pages.dev/lab/#benchmark) times only the recorded investigation on your device. [Earlier measurements](performance.md) cover the HTTP server, memory and storage costs separately.
