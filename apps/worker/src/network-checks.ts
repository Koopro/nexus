import { dueNetworkTargets, recordNetworkObservation, type Database } from '@nexus/database';
import { checkNetworkTarget, type NetworkCheckTarget } from './network.js';

export async function processNetworkChecks(
  db: Database,
  check: typeof checkNetworkTarget = checkNetworkTarget,
  now = new Date(),
  clock = () => new Date(),
) {
  const targets = await dueNetworkTargets(db, now);
  let checked = 0;
  for (let offset = 0; offset < targets.length; offset += 5) {
    const batch = targets.slice(offset, offset + 5);
    await Promise.all(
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
  }
  return { checked };
}
