# Nexus from source: a static Rust binary plus the built Nuxt panel.
# Running Nexus natively with systemd (scripts/install.sh) gives the most accurate host stats;
# see compose.yaml for what the container needs to see the host.
#
#   docker compose up -d --build

FROM node:22-bookworm-slim AS panel
WORKDIR /src/panel
RUN corepack enable
COPY panel/package.json panel/pnpm-lock.yaml panel/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY panel/ ./
RUN pnpm build

# Alpine builds against musl, so the binary is static and also runs on machines the hub
# installs it on, whatever their Linux.
FROM rust:1-alpine AS agent
RUN apk add --no-cache musl-dev cmake make perl clang
WORKDIR /src/agent
COPY agent/ ./
RUN cargo build --release --locked

FROM debian:bookworm-slim AS bundle
COPY --from=agent /src/agent/target/release/nexus /bundle/nexus/nexus
COPY --from=panel /src/panel/.output/public /bundle/nexus/panel
COPY scripts/install.sh deploy/nexus.service /bundle/nexus/
# What the hub hands out to machines being added: this build (without the panel) and the
# installer. Built in this stage so the final image needs no extra tools.
RUN set -eu; \
    case "$(dpkg --print-architecture)" in armhf) a=armv7 ;; *) a="$(dpkg --print-architecture)" ;; esac; \
    mkdir -p /dist; cp /bundle/nexus/install.sh /dist/; \
    tar -czf "/dist/nexus-linux-$a.tar.gz" --owner=0 --group=0 --exclude=nexus/panel -C /bundle nexus; \
    cd /dist && sha256sum nexus-*.tar.gz > SHA256SUMS

# Small final image: the binary is static, and plain Alpine already has CA certificates, a shell
# for the entrypoint and busybox ping (for ping monitors). Only the helpers for backups to SMB
# and NFS shares are added.
FROM alpine:3
RUN apk add --no-cache cifs-utils nfs-utils
COPY --from=bundle /bundle/nexus/nexus /usr/local/bin/nexus
COPY --from=bundle /bundle/nexus/panel /usr/share/nexus/panel
COPY --from=bundle /dist /usr/share/nexus/dist
COPY deploy/docker-entrypoint.sh /usr/local/bin/nexus-entrypoint
# Stacks run through Docker Compose, talking to the host's Docker over the socket. Only the
# compose binary is copied (run as standalone docker-compose); the docker CLI isn't needed,
# containers are handled through the Docker API.
COPY --from=docker:cli /usr/local/libexec/docker/cli-plugins/docker-compose /usr/local/bin/docker-compose
# mimalloc (static build) commits memory lazily: ~14 MB idle instead of ~25 MB.
ENV MIMALLOC_ARENA_EAGER_COMMIT=0
EXPOSE 8790
VOLUME ["/var/lib/nexus"]
ENTRYPOINT ["/usr/local/bin/nexus-entrypoint"]
CMD ["serve"]
