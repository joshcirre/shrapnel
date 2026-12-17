# Performance on the Fire Drill workloads

For the recent compiler and runtime changes, see [the native and browser measurements](interpreter.md). The historical results below use an earlier baseline and cover the interpreter, HTTP requests and storage.

Measured on [c82518f](https://github.com/joshcirre/shrapnel/commit/c82518f800b05e5695eacfd29156a3ea09e2e21f) with Rust 1.100.0, Node 26.14.0 and an Apple M5 Max running macOS on arm64. The interpreter, journal and HTTP measurements answer different questions. Each number describes this workload on this machine. CPU load, filesystem, network, host limits and model inference can change the results substantially.

## Interpreter

The [same Rust harness](../examples/measure.rs) ran against [12f24dc](https://github.com/joshcirre/shrapnel/commit/12f24dce66a54eff8be0485d1f4ff34b7a471ea5) and the measured revision. Both used the same source programs and input data. Each case warms up and selects a batch size, targeting at least 8 ms. The harness takes the median of 31 batch means in each process. The table uses the median of five runs per revision, alternating which binary starts first. Times include computation and dropping the result. They exclude process startup and disk I/O. [All ten run medians per case](../bench/interpreter.json)

| Work per operation | Earlier | Measured | Speedup |
| --- | ---: | ---: | ---: |
| Compile the expanded checkout source | 141.194 µs | 112.154 µs | 1.26× |
| Build the three-decision checkout summary | 171.447 µs | 57.319 µs | 2.99× |
| Replay 100 traffic decisions | 2.784 ms | 0.785 ms | 3.55× |
| Build 1,000 distinct buttons | 5.093 ms | 0.373 ms | 13.66× |
| Render one record from 1,000 | 121.251 µs | 1.118 µs | 108.45× |
| Plan a one-row edit among 1,000 | 118.569 µs | 1.214 µs | 97.67× |
| Count a table and edit one record in the offline player | 723.797 µs | 3.453 µs | 209.61× |

The largest ratios come from eliminating work proportional to the entire table. Screens borrow unchanged state. A write copies the path to a row in an ordered persistent tree. The offline player skips journal evidence it will discard. A plain `count()` can use the stored table size. A filtered count still visits rows. The one-row edit is an in-memory plan, with durable latency measured below.

The parser borrows tokens and stores owned names in the compiled program. Loop bindings reuse a scope, local declarations retain their own scope, and intermediate screens skip layout construction. Long lists of distinct buttons use indexed duplicate checks. Mixed forms with overlapping sets of bound arguments can still require pairwise checks.

## Retaining review history

The [revision workload](../examples/revisions.rs) makes 150 successive proposals. Each counts matching entries from 1,000 rows. It checks the predictions at three historical checkpoints and requires the same final digest across all runs. The comparison uses [f2f9f93](https://github.com/joshcirre/shrapnel/commit/f2f9f934e4215a6670190dd97e74eb6dd60e6d99), the revision immediately before scan evidence began sharing immutable table roots. The earlier interpreter baseline predates shared rooms.

| Median of five fresh processes | Earlier | Measured |
| --- | ---: | ---: |
| Process peak resident memory | 129.2 MiB | 6.1 MiB |
| Time inside the proposal loop | 113.362 ms | 55.813 ms |

Peak resident memory comes from `/usr/bin/time` and includes the process and runtime. The timed loop excludes startup, fixture construction and the final historical checks. [Run samples and digest](../bench/history.json)

Snapshots retain old versions while history needs them. Writes that replace many rows keep more data alive. Scanned proposals still check membership and versions and hash their actual evidence. A change followed by a revert still invalidates a draft.

## Authenticated local HTTP

The [room benchmark](../bench/live.mjs) runs a release distribution binary against a fresh temporary SQLite database with `synchronous=FULL`. Each sample includes Node fetch, HTTP over loopback, identity checks, the request, interpreter work, and reading the JSON response. The commit samples include persistence of a new proposal or revision. The first observation has 50 warm-up requests. Most cases use a single sequential client. [Recorded results](../bench/room.json)

| Operation | Requests | Median | p95 |
| --- | ---: | ---: | ---: |
| Agent observes the incident | 500 | 0.181 ms | 0.312 ms |
| Agent previews a decision | 500 | 0.129 ms | 0.194 ms |
| Commit a draft or revision | 500 | 0.499 ms | 0.609 ms |
| Reviewer opens the current forecast | 500 | 0.155 ms | 0.211 ms |
| Poll an unchanged room | 500 | 0.082 ms | 0.110 ms |
| Poll with eight concurrent clients | 1,000 | 0.392 ms | 0.936 ms |
| Restart, recover 501 events, open first view | 11 | 18.051 ms | 19.591 ms |

One reviewer approves the last revision. Each restart checks the committed metrics and verifies the same digest. The final file occupied 274,432 bytes. The restart p95 is the maximum of eleven samples. These are local latency measurements. They do not measure production throughput, remote Postgres, a deployed Worker, browser paint or model inference. The native server serializes state transitions for a given session. See [session bounds](sessions.md) before planning a workload.

## Reproduce

Use a Git checkout with both historical commits available, the pinned Rust toolchain, a C toolchain, Node 26, tar and BSD or GNU `/usr/bin/time`. Run on a quiet machine. The comparison scripts build isolated Git archives in `target/`. They leave the working tree and branch in place. The live benchmark starts its own private temporary host.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
./frag dist
node bench/compare.mjs > target/interpreter.json
node bench/history.mjs > target/history.json
node bench/live.mjs > target/room.json
node bench/report.mjs target > target/performance.html
```

Open `target/performance.html` for the interpreter, HTTP and memory results. To view the recorded measurements without running benchmarks, use `node bench/report.mjs > target/performance.html`. Rebuild the executable before timing changes. Keep semantic tests, the run samples and the machine details with any speed claim.
