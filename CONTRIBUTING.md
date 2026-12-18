# Contributing to Nexus

Nexus replaces Portainer, Uptime Kuma and Homarr with one small Rust binary (`agent/`) and a
static Nuxt panel (`panel/`). These rules hold for every change.

## Stay lightweight

- Nexus has to stay far smaller and lighter than the tools it replaces. `scripts/size-check.sh`
  (and the `size` CI job) fails when the binary, the panel or the hub's idle memory goes over
  `scripts/size-budget.env`. Run it after `cargo build --release` and `pnpm build`.
- Before adding a Rust crate, check what it costs (`cargo bloat --release --crates`). Prefer
  std, crates already in the tree, or a small amount of own code. Turn off default features.
- No new runtime (no Node, Python, JVM, database server) on the hub or agents. Data stays in
  files under `data_dir`.
- Panel: heavy libraries (editors, terminals, charts) load only on the page that needs them,
  never in the first load. Icons come from the bundled Lucide set.
- Background work must be idle-cheap: no busy polling, caches with short lifetimes, nothing runs
  for a page nobody has open.
- Raising a budget is allowed only with a reason in the commit message and a line in the
  budget file's history.

## Every feature

1. Notes under `## Unreleased` at the top of `CHANGELOG.md` (what users get, plain words).
2. `README.md` updated: the features table, and config/API/security sections if touched.
3. `scripts/bump-version.sh` (sets agent/Cargo.toml, agent/Cargo.lock, panel/package.json and
   turns `## Unreleased` into the new version's section).
4. Commit subject starts with `feat`. `scripts/check-release.sh` (and CI) fails a feature commit
   without a version bump, CHANGELOG and README change.

## Security always

- Every new API route sits behind the existing auth and role checks; changes check the Origin
  (see `agent/src/security.rs`). Secrets never go back to the browser.
- Validate input that reaches a command, a path or a URL; no shell strings, pass arguments.
- Integrations and plugins get the least access that works, and their tokens are scoped.
- Text from outside (container names, monitor responses, plugin data) is shown with text
  bindings, never `v-html`.
