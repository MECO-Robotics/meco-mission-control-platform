FROM rust:1-bookworm AS build
WORKDIR /build
COPY backend/Cargo.toml backend/Cargo.lock backend/catalog.json backend/tutorial.json backend/
COPY backend/src/ backend/src/
COPY contracts/platform/bootstrap/v1/contract.json contracts/platform/bootstrap/v1/contract.json
WORKDIR /build/backend
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates wget \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -m 700 -o 10001 -g 10001 /app/data
WORKDIR /app
COPY --from=build /build/backend/target/release/mission-control-api /usr/local/bin/
ENV NODE_ENV=production MC_HOST=0.0.0.0 MC_PORT=8080 MC_DATABASE=/app/data/workspace.sqlite
USER 10001:10001
EXPOSE 8080
CMD ["mission-control-api"]
