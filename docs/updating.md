# Updating Nexus

The hub looks for a new Nexus release on GitHub twice a day. When there is one, **Nexus
updates** in the sidebar shows *New* (admins only). Open it, read *What's new*, review the target
count and press
**Update now**:

1. The hub downloads the release's `SHA256SUMS` and its signature `SHA256SUMS.minisig` and checks
   the signature against the key built into Nexus. Then it downloads one archive per CPU type it
   needs (amd64, arm64, armv7) and checks each against the signed list.
2. It sends each linked machine its archive, one after another. The machines need no internet.
3. Every machine checks the signature and the checksum **again, with its own key**, before it
   installs anything. A hub that was taken over, a changed download or a stolen agent token can't
   put foreign code on a machine. Going back to an older version is refused too: the signature
   names the version.
4. The machine runs the new binary once (`--version` must match, `check-config` must accept its
   `nexus.toml`), keeps the old one as `nexus.prev`, swaps the binary in one rename and restarts
   into it in the same process (systemd sees no stop).
5. The hub goes last. It also swaps its panel files, `nexusctl` and the archives it hands out to
   machines being added, then restarts. Signed-in people stay signed in; the page reloads itself.

If a new version does not stay up for a minute three starts in a row, the machine puts
`nexus.prev` back by itself. The hub also restores the previous panel, served archives, checksums
and installer; the node restores its previous local `nexusctl`. Backups of these companion
files are kept only during probation. An agent-only rollout leaves the hub's download bundle
unchanged. This is per-machine recovery: rolling back the hub does not roll back an agent that
successfully updated.

The **installed** version prepares the rollback. If it predates transactional package updates,
the first update still has the old binary-only behavior. Use the normal native installer
(`sudo nexusctl update`) to establish the new version before relying on automatic full-package
rollback. Container installations still update by replacing the image. Native remote updates
require separate, writable install directories for the panel and served downloads, outside the
data directory.

Only admins can start an update. Machines that can't update themselves keep working and show why:

| Shown | What to do |
| --- | --- |
| Too old to update itself | Once, on that machine: `sudo nexusctl update` |
| Built without the signing key | Builds from source have no key: `sudo nexusctl update` from a release, or set `public_key` |
| Runs in Docker | `docker compose pull && docker compose up -d` |
| Updates are off | `[update] allow_remote = false` in its `nexus.toml` |

## Exclude a machine from a fleet update

In **Nexus updates → Machines**, use the lock button to hold a machine back and confirm the
change. The machine stays visible with its version and a badge. The rollout review lists held
machines behind the available release, but does not select them. A newly set hold can remove a
target from an already open review; clearing a hold does not add a target to that review. The
hub excludes held IDs before dispatch and rejects hold changes while a rollout or hub restart
is pending. No update starts when a hold is cleared. Review a new rollout to update the
remaining machines even if the hub is already current.

Holds are administrator-session only and stored privately by exact machine ID in the hub's
`update-holds.json` data file. Unlinking and relinking the same ID keeps its hold; another ID is
a separate machine. If the file cannot be read, Nexus refuses fleet updates until the original
hold state is recovered and the hub is restarted. The file remains on disk across native
rollback but a binary predating this feature does not enforce it. A hold only applies to this
hub's **Nexus** fleet rollout, not Docker updates, manual installers or another hub.

## Settings

```toml
[update]
check = true            # the hub looks for new releases by itself
interval_hours = 12
allow_remote = true     # let the hub install updates on this machine
# public_key = "RWQ..."  # minisign key releases must be signed with; default: built in
# url = "https://api.github.com/repos/Koopro/nexus/releases/latest"
```

Nothing is installed automatically: the hub only looks. Agents never go online for updates.

## For maintainers: signing releases

Releases are signed with [minisign](https://jedisct1.github.io/minisign/). Once:

```sh
minisign -G -W -p nexus-update.pub -s nexus-update.key   # -W: no password, the secret is in GitHub
```

- Repository secret `MINISIGN_SECRET_KEY`: the whole content of `nexus-update.key`. Keep an
  offline copy; never commit it.
- Repository variable `NEXUS_UPDATE_KEY`: the second line of `nexus-update.pub`. The release
  workflow builds it into every binary and refuses to publish without it.

The workflow signs `SHA256SUMS` with the trusted comment `nexus <version>`. To sign by hand:

```sh
minisign -S -s nexus-update.key -m SHA256SUMS -t "nexus 1.0.0-alpha.1"
```

Changing the key later means every machine needs one manual `nexusctl update` (or the new
`public_key` in its `nexus.toml`), so keep it.

## Maintainer release-package smoke

The **Packaged release smoke** workflow builds two fixture versions from the same commit and
signs them with an ephemeral test key. Two disposable Ubuntu amd64 VMs running systemd exercise
fresh install, agent enrollment, signed rollout, forced rollback, and a successful retry.
The rollback check compares the executable, panel, served archives, checksums and installer,
and verifies that the account, node link and settings survive.

This test does not publish releases or verify a first upgrade from a legacy updater. It runs on
relevant package and updater changes in `dev`; see `packaged-release-smoke-evidence/summary.txt`
in the workflow artifacts.
