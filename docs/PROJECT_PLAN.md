# NEXUS project plan

## Current release: 1.0.0-rc.1

Software-complete. Audit findings and priorities are in
[PROJECT_COMPLETION_PLAN.md](PROJECT_COMPLETION_PLAN.md), and test evidence is in
[VERIFICATION.md](VERIFICATION.md).

History: Milestone 1 (`89f82b4`, `eb9fdd0`), 2A infrastructure (`e67eb2f`), 2B topology (`348f077`),
2C backups and notifications (`07cc567`), 2D network (`e6a2aa0`), 3A security (`18e8673`), then the
completion release on branch `release/1.0`.

## Path to 1.0.0

1. Approve and run the production deployment. See the [gates](DEPLOYMENT.md#approval-gates).
2. Install the collector and decide on Docker access.
3. Configure a private ntfy topic and confirm a real notification arrives.
4. Connect one real backup workflow.
5. Run for a week, then restore a real backup into a throwaway container.
6. Tag `v1.0.0`.

## Next improvements

P2 items in [PROJECT_COMPLETION_PLAN.md](PROJECT_COMPLETION_PLAN.md#p2-important-improvements-not-release-blockers).

## Decisions

- Local-first: loopback only, with no public access in scope.
- No Docker socket in the Compose stack. Host data comes from a separate collector.
- Logical services, Docker resources, and configured dependencies are distinct. Dependencies document
  operator intent and are never inferred.
- NEXUS observes backups and never executes them.
- Device telemetry waits for verified hardware revisions and a documented read-only interface. The
  capabilities of the Starlink Mini, TL-SG108E, and Cudy AP3600 remain unverified.
- The remaining design decisions are recorded in
  [PROJECT_COMPLETION_PLAN.md](PROJECT_COMPLETION_PLAN.md#decisions).

## Repository

No Git remote exists. CI in `.github/workflows/ci.yml` has therefore never run. To enable it, create
the repository, add it as a remote, and push. Do not rewrite history.
