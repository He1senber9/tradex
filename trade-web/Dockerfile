# syntax=docker/dockerfile:1

FROM rust:1.94-bookworm AS builder

WORKDIR /app
COPY . .
RUN cargo build --release --locked -p trade-web

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 tradex \
    && useradd --uid 10001 --gid tradex --no-create-home --shell /usr/sbin/nologin tradex

COPY --from=builder /app/target/release/trade-web /usr/local/bin/trade-web

USER tradex
EXPOSE 3000

ENV BIND_ADDRESS=0.0.0.0:3000
ENV LOG_FORMAT=json

ENTRYPOINT ["trade-web"]
