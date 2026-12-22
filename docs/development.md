# Building and developing Nexus

## Build

You need Rust (stable) and Node.js 22 with pnpm.

```sh
cd agent && cargo build --release            # -> agent/target/release/nexus
cd ../panel && pnpm install && pnpm build     # -> panel/.output/public
```

Static builds for other machines, as the releases have them, with
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) (`pip install ziglang cargo-zigbuild`):

```sh
rustup target add aarch64-unknown-linux-musl
cd agent && cargo zigbuild --release --target aarch64-unknown-linux-musl
cd .. && ./scripts/package.sh agent/target/aarch64-unknown-linux-musl/release/nexus arm64
# -> dist/nexus-linux-arm64.tar.gz; reinstall the hub from the checkout to hand it out
```

Targets: `x86_64-unknown-linux-musl` (amd64), `aarch64-unknown-linux-musl` (arm64),
`armv7-unknown-linux-musleabihf` (armv7).

## Releases

Pushing a tag such as `v1.0.0-alpha.1` to GitHub runs `.github/workflows/release.yml`: static
builds for all three CPU types, the source archive, `plugins.json` (the packages in [`plugins/`](../plugins)), `SHA256SUMS`, `install.sh` and a multi-arch
image on ghcr.io. `SHA256SUMS` is signed with minisign so machines can update themselves safely;
set up the signing key once as described in [docs/updating.md](updating.md). The one-line hub install needs those release files to be downloadable without a
login, so the repository (or at least its releases) must be public.

## Development

```sh
# Terminal 1: a hub on 127.0.0.1:8790 (create a dev config with the commands above)
cd agent && cargo run -- --config ./nexus.dev.toml

# Terminal 2: the panel with hot reload, proxying /api to the hub
cd panel && pnpm dev
```

## Every feature

Each feature ships with notes under `## Unreleased` in CHANGELOG.md, an updated README, and a new
version from `scripts/bump-version.sh` (sets Cargo.toml, Cargo.lock and package.json, and turns
the notes into the version's section). `scripts/check-release.sh` and CI fail a `feat` commit
that skips one of them, and `scripts/size-check.sh` fails one that makes Nexus too big. The
working rules are in [CONTRIBUTING.md](../CONTRIBUTING.md).

`cargo test`, `cargo clippy`, and `pnpm typecheck` run in CI.
