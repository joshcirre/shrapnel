FROM rust:1.100.0-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY tests tests
COPY apps apps
RUN cargo test --release --locked && cargo build --locked --release

FROM debian:bookworm-slim
WORKDIR /desk
COPY --from=build /build/target/release/shrapnel /usr/local/bin/shrapnel
COPY apps apps
RUN mkdir .shrapnel && chown 10001:10001 .shrapnel
USER 10001:10001
EXPOSE 7310
ENTRYPOINT ["shrapnel"]
CMD ["dev", "--container"]
