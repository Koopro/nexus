'use client';

import BackupVisibility from '../backup-visibility';
import { PageHeader } from '../ui';

export default function BackupsPage() {
  return (
    <>
      <PageHeader
        title="Backups"
        description="Results reported by your backup workflows. NEXUS never runs backups."
      />
      <BackupVisibility />
    </>
  );
}
