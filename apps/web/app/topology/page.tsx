'use client';

import ServiceTopology from '../service-topology';
import { PageHeader } from '../ui';

export default function TopologyPage() {
  return (
    <>
      <PageHeader
        title="Topology"
        description="Logical services, their resources, and configured dependencies."
      />
      <ServiceTopology />
    </>
  );
}
