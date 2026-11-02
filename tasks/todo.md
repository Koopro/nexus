# NEXUS completion

- [x] Audit repository and run baseline checks
- [x] Execute Milestone 3A.1 verification on disposable PostgreSQL
- [x] Write `docs/PROJECT_COMPLETION_PLAN.md`
- [x] Fix P0 data, reliability, and security defects
- [x] Complete P1 features: overview, navigation, incidents, notifications, settings
- [x] Harden images and Compose, and add the collector overlay and reporter
- [x] Verify on production images: journeys, upgrade, restore, Docker Engine, scale
- [x] Finish documentation and tag `v1.0.0-rc.1`

## Review

Software-complete at `1.0.0-rc.1`, on branch `release/1.0`. Details and limits are in
`docs/VERIFICATION.md`. The real-stack run found defects that mocked tests had hidden for several
milestones: the Network page failed on any real target, hostname HTTP checks always failed, and a first
install could race PostgreSQL startup. Rerunning everything after dependency upgrades caught two more.

Remaining work needs approval: see the gates in `docs/DEPLOYMENT.md`.
