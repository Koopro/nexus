# Hub image: Rust binary plus the built Nuxt panel.
# Running Nexus natively with systemd (scripts/install.sh) gives the most accurate host stats;
# see compose.yaml for what the container needs to see the host.

FROM node:22-bookworm-slim AS panel
WORKDIR /src/panel
RUN corepack enable
COPY panel/package.json panel/pnpm-lock.yaml panel/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY panel/ ./
RUN pnpm build

FROM rust:1-bookworm AS agent
WORKDIR /src/agent
COPY agent/ ./
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates bash && rm -rf /var/lib/apt/lists/*
COPY --from=agent /src/agent/target/release/nexus /usr/local/bin/nexus
COPY --from=panel /src/panel/.output/public /usr/share/nexus/panel
EXPOSE 8790
VOLUME ["/var/lib/nexus"]
ENTRYPOINT ["/usr/local/bin/nexus"]
CMD ["--config", "/etc/nexus/nexus.toml", "serve"]
