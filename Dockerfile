FROM rust:1.100.0-bookworm AS build
WORKDIR /build
RUN rustup target add wasm32-unknown-unknown
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY tests tests
COPY apps apps
RUN cargo test --release --locked && cargo build --locked --release
RUN RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/shrapnel" \
    cargo build --locked --profile web --lib --no-default-features --target wasm32-unknown-unknown
RUN RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/shrapnel" \
    cargo build --locked --profile web --lib --no-default-features --features sessions \
      --target wasm32-unknown-unknown --target-dir target/room-runtime

FROM debian:bookworm-slim
WORKDIR /desk
COPY --from=build /build/target/release/shrapnel /usr/local/bin/shrapnel
COPY --from=build /build/target/wasm32-unknown-unknown/web/shrapnel.wasm ./target/wasm32-unknown-unknown/web/shrapnel.wasm
COPY --from=build /build/target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm ./target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm
COPY apps apps
RUN mkdir -p .shrapnel target/site && chown 10001:10001 .shrapnel target/site
USER 10001:10001
EXPOSE 7310 7316
ENTRYPOINT ["shrapnel"]
CMD ["dev", "--container"]
