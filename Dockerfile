FROM rust:1.100.0-bookworm AS build
WORKDIR /build
RUN rustup target add wasm32-unknown-unknown
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY integrations/realtime/session.mjs integrations/realtime/session-cloudflare.mjs integrations/realtime/
COPY tests tests
COPY docs/syntax.md docs/syntax.md
COPY examples/browser examples/browser
COPY examples/frag examples/frag
COPY examples/on-call examples/on-call
COPY examples/refunds examples/refunds
COPY examples/tab examples/tab
COPY examples/junior-check/review.shrun examples/junior-check/review.shrun
COPY apps apps
RUN cargo test --locked
RUN RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/shrapnel" \
    cargo build --locked --profile web --lib --no-default-features --target wasm32-unknown-unknown
RUN RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/shrapnel" \
    cargo build --locked --profile web --lib --no-default-features --features sessions \
      --target wasm32-unknown-unknown --target-dir target/room-runtime
RUN RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/shrapnel" \
    cargo build --locked --profile web --lib --no-default-features --features playback \
      --target wasm32-unknown-unknown --target-dir target/site-runtime
ARG SHRAPNEL_EMBED=tests/fixtures/fire-drill/live.shr
ARG SHRAPNEL_REVISION
RUN SHRAPNEL_WEB_TARGET=/build/target SHRAPNEL_EMBED="$SHRAPNEL_EMBED" \
    cargo build --locked --profile dist --features embed --bin frag && \
    target/dist/frag --app @embedded test

FROM debian:bookworm-slim
WORKDIR /desk
COPY --from=build /build/target/dist/frag /usr/local/bin/frag
RUN ln -s frag /usr/local/bin/shrapnel
COPY apps apps
RUN mkdir -p .shrapnel target/site target/browser-site && \
    chown 10001:10001 .shrapnel target/site target/browser-site
USER 10001:10001
EXPOSE 7310 7316
ENTRYPOINT ["frag"]
CMD ["dev", "--container"]
