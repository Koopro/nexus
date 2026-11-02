'use client';

import NetworkObservability from '../network-observability';
import { PageHeader } from '../ui';

export default function NetworkPage() {
  return (
    <>
      <PageHeader
        title="Network"
        description="Explicitly configured DNS, TCP, and HTTP(S) reachability checks."
      />
      <NetworkObservability />
    </>
  );
}
