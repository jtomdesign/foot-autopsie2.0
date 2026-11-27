# ---------- Frontend build ----------
FROM node:22-bookworm-slim AS web
WORKDIR /web
COPY package.json package-lock.json ./
RUN npm ci
COPY index.html vite.config.js eslint.config.js ./
COPY src ./src
COPY public ./public
RUN npm run build

# ---------- Rust backend build ----------
FROM rust:1.85-bookworm AS builder
WORKDIR /app
COPY server/Cargo.toml server/Cargo.lock* ./
COPY server/src ./src
COPY server/migrations ./migrations
RUN cargo build --release

# ---------- Runtime ----------
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /app/target/release/fa-server /usr/local/bin/fa-server
COPY --from=builder /app/migrations ./migrations
COPY --from=web /web/dist ./static
ENV STATIC_DIR=/app/static
EXPOSE 8080
CMD ["fa-server"]
