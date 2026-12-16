# Interpreter performance

**A three-decision Fire Drill checkout went from 45.9 to 25.6 µs on an Apple M5 Max.** That is 44% less time. Across eight native workloads, median elapsed time fell by 24–63%. These measurements cover the compiler and interpreter. A live model, network calls or durable storage can still dominate an application's response time.

This compares the [prior interpreter](https://github.com/joshcirre/shrapnel/commit/43006006ed3042935c184eb717ec7a8c3bb0d47f) with [the optimized implementation](https://github.com/joshcirre/shrapnel/commit/8329a0f1eb8f0cdaed8d3366bb9797619a91f567). Both revisions already have the playable cube and checkout comparison. The measurements used Rust 1.100.0, Node 26.14.0 and macOS on arm64.

## Native release

| Operation | Before (µs) | After (µs) | Less time |
| --- | ---: | ---: | ---: |
| Compile the checkout source | 93.505 | 68.351 | 26.9% |
| Read one row in a 1,000-row table | 0.914 | 0.684 | 25.2% |
| Plan one edit in a 1,000-row table | 0.990 | 0.708 | 28.5% |
| Play three checkout decisions and summarize | 45.878 | 25.556 | 44.3% |
| Replay 100 rollout decisions | 640.602 | 339.339 | 47.0% |
| Build 1,000 buttons | 326.555 | 249.048 | 23.7% |
| Count 1,000 rows and edit one | 2.803 | 1.865 | 33.5% |
| Read 3,000 local variables | 742.745 | 273.717 | 63.1% |

[Native samples](../bench/runtime/native.json) · [Rust harness](../examples/measure.rs)

Three changes account for most of the work removed.

- **Reading a row.** A local name can refer to the exact record version read by the program. Reading a field no longer builds a map of every field. A later write leaves the earlier value intact. Small scopes use a stack. Larger generated programs get a name index after 64 bindings, so the thousandth lookup stays cheap.
- **Playing a run.** A private run moves its working state between decisions. Browser playback borrows existing answers and collects only the next wait and preview effects. Shared sessions still record the reads, versions, answers and effects they need to validate changes. Both paths use the same action, grant and reply checks.
- **Compiling source.** Nested blocks borrow the enclosing type scope until a declaration extends it. The lexer handles common ASCII whitespace directly, retains Unicode whitespace support and avoids checking identifier bytes twice. Raw module names still get the full check.

## Browser interpreter

The [browser harness](../bench/browser.mjs) loads the same site manifest and generated runtime interface for both revisions. It uses the actual import-free Wasm binaries in offline pages and checks that every case returns the same result. Each timed call includes the browser bridge, JSON encoding and decoding, and the interpreter. The last row creates a fresh, isolated Wasm instance for each edit. The other rows reuse initialized instances.

**Reduction in elapsed time** with the default builds and with the size profile held fixed

| Operation | Chromium | WebKit | Firefox | Chromium, both size-optimized |
| --- | ---: | ---: | ---: | ---: |
| Replay three recorded replies | 55.0% | 55.0% | 57.1% | 29.4% |
| Change the last reply and review the new draft | 52.0% | 55.6% | 45.0% | 24.5% |
| Fork an order at the payment timeout | 45.5% | 46.2% | 38.9% | 16.9% |
| Play eight notes through the agent interface | 47.8% | 45.0% | 36.4% | 22.4% |
| Check the order program in a fresh instance | 31.2% | 0.0% | 25.0% | 2.7% |

The default `web` profile changed from `opt-level = "s"` to `2`. The site interpreter grew from 664,280 to 761,494 bytes, or from 207,117 to 262,853 bytes with Node's default DEFLATE settings. The extra 55,736 compressed bytes buy faster repeat execution. For a smaller artifact use `CARGO_PROFILE_WEB_OPT_LEVEL=s ./website/build.sh`. The last column isolates the interpreter changes with that setting on both versions. Actual transfer size depends on the host.

WebKit reported exactly 500 µs for every round of the fresh editor check. A [longer run](../bench/runtime/webkit-check.json) targeting 96 ms batches showed a **slowdown** from 441 to 480 µs (+8.8%) with overlapping round timings. Fresh checks include WebAssembly instance setup. Keep that cost separate from the native compiler or the already-running player. The editor still gives every check its own isolated instance. To repeat the longer run, use the [extended harness](https://github.com/joshcirre/shrapnel/commit/c0c9a40c1c8931129add457421092cd3dac8349d) or newer and run `BROWSER=webkit MIN_BATCH_MS=96 ONLY_CASE=check node bench/browser.mjs`.

[Chromium 160](../bench/runtime/chromium.json) · [WebKit 27.2](../bench/runtime/webkit.json) · [Firefox 162](../bench/runtime/firefox.json) · [Matched size profile](../bench/runtime/matched.json)

## Reproduce this comparison

Both harnesses archive the baseline in a temporary directory, compile both versions with the same toolchain and use the same inputs. Run in a Git clone with both commits available. Use `8329a0f` for the original experiment or run from your current checkout to measure newer changes. Install Rust with the `wasm32-unknown-unknown` target, a C toolchain, Node and tar.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
base=43006006ed3042935c184eb717ec7a8c3bb0d47f
npm ci --prefix tests/browser
npm run browsers --prefix tests/browser
./website/build.sh
node bench/compare.mjs "$base" > target/native.json
node bench/browser.mjs "$base" > target/chromium.json
BROWSER=webkit node bench/browser.mjs "$base" > target/webkit.json
BROWSER=firefox node bench/browser.mjs "$base" > target/firefox.json
CARGO_PROFILE_WEB_OPT_LEVEL=s node bench/browser.mjs "$base" > target/matched.json
./website/build.sh
```

Run on a quiet machine. Each comparison alternates which version runs first over five rounds. A warmup sets a batch size targeting at least 8 ms, then the harness takes the median of 31 batch means. The tables use the median of the five round medians. Each JSON file preserves all ten round medians in nanoseconds per operation. A 10% reduction requires `after_ns <= 0.9 × before_ns` for that case. Check each workload independently.

Timing excludes toolchain builds, downloads, one-time Wasm compilation, drawing, input latency, disk access and model inference. The [on-device benchmark](https://shrapnel-lang.pages.dev/#benchmark) times only the recorded investigation on your device. [Earlier measurements](performance.md) cover the HTTP server, memory and storage costs separately.
