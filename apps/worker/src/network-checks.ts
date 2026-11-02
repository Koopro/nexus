import { dueNetworkTargets, recordNetworkObservation, type Database } from '@nexus/database';
import { checkNetworkTarget, type NetworkCheckTarget } from './network.js';

const PROBE_CONCURRENCY = 5;
const MAX_TARGETS = 250;

export async function processNetworkChecks(
  db: Database,
  check: typeof checkNetworkTarget = checkNetworkTarget,
  now = new Date(),
  clock = () => new Date(),
  shouldStop: () => boolean = () => false,
) {
  let checked = 0;
  let failed = 0;
  // Targets are claimed per batch, so a claim never ages while waiting behind slower probes.
  for (let claimed = 0; claimed < MAX_TARGETS && !shouldStop(); claimed += PROBE_CONCURRENCY) {
    const batch = await dueNetworkTargets(db, claimed === 0 ? now : clock(), PROBE_CONCURRENCY);
    if (!batch.length) break;
    const results = await Promise.allSettled(
      batch.map(async (target) => {
        const probeTarget: NetworkCheckTarget = {
          checkType: target.checkType as NetworkCheckTarget['checkType'],
          host: target.host,
          url: target.url,
          port: target.port,
          resolver: target.resolver,
          expectedStatus: target.expectedStatus,
          timeoutMs: target.timeoutMs,
        };
        const result = await check(probeTarget);
        await recordNetworkObservation(db, target.id, result, clock());
        checked += 1;
      }),
    );
    failed += results.filter((result) => result.status === 'rejected').length;
  }
  // Failed persists keep their claim until it expires, so the loop cannot spin on them.
  if (failed) throw new Error(`Network observations failed to persist for ${failed} target(s)`);
  return { checked };
}
