FROM node:22-bookworm-slim AS frontend
WORKDIR /web
COPY web/package*.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
WORKDIR /code
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
COPY --from=frontend /web/dist/ ./web/dist/
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && apt-get clean
COPY --from=backend /code/target/release/cinema /usr/local/bin/cinema
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/cinema"]
CMD ["serve"]
