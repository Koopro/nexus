# Updating Nexus

The hub looks for a new Nexus release on GitHub twice a day. When there is one, **Nexus
updates** in the sidebar shows *New* (admins only). Open it and press **Update all machines**:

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
`nexus.prev` back by itself and the update page says so.

Only admins can start an update. Machines that can't update themselves keep working and show why:

| Shown | What to do |
| --- | --- |
| Too old to update itself | Once, on that machine: `sudo nexusctl update` |
| Built without the signing key | Builds from source have no key: `sudo nexusctl update` from a release, or set `public_key` |
| Runs in Docker | `docker compose pull && docker compose up -d` |
| Updates are off | `[update] allow_remote = false` in its `nexus.toml` |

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

The **Packaged release smoke** Actions workflow tests the pinned baseline and
candidate source revisions with the release build and packaging tools (currently
amd64). Its preview trigger is limited to `feature/release-package-smoke`;
there is no tag/release publish job and it does not use a production signing key.
Update the pinned candidate and baseline in the workflow for a later release.
Once the workflow is on the default branch it can also be started manually.

It boots two independent Ubuntu systemd guests from the official image and runs
the original release installer for the hub. An agent uses the version served by
that hub, and the test checks first-run setup, regular panel authentication and
the linked agent API. It then uses an ephemeral fixture signing key configured via
`[update] public_key` and an isolated release endpoint. Both nodes use the actual
signed self-update path; the test does not change validation or the rollback code.

The first time the signed candidate is installed, the harness interrupts the
running service three times during probation on each test guest. Real systemd
restarts run Nexus's built-in rollback; the test checks old binary hashes and
versions, active services, the saved layout, existing account and sign-in, node registration
and both config files. Binary rollback does not assert that the served panel or
agent install archive reverted; the output records each observed version.
Hard-crash rollback does not preserve the in-memory session. The next signed
rollout must stay up long enough for both nodes to report success, and the
session must survive that graceful update restart.

Read `packaged-release-smoke-evidence/summary.txt` in the workflow artifacts.
This uses disposable guests and data only; it is not an update or restart test
against an existing machine or production release.
