import { and, desc, eq, gt, inArray, isNotNull, lte, ne, or, sql } from 'drizzle-orm';
import type { BackupJobInput, BackupJobUpdate, BackupReportInput } from '@nexus/contracts';
import type { Database } from './index.js';
import * as schema from './schema.js';

type BackupAttemptStatus = 'running' | 'success' | 'failure';
type BackupStore = Pick<Database, 'query' | 'insert' | 'update'>;

export class BackupError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly statusCode: number,
  ) {
    super(message);
    this.name = 'BackupError';
  }
}

export function backupConditionStates(
  job: {
    enabled: boolean;
    expectedIntervalSeconds: number | null;
    gracePeriodSeconds: number;
    runningTimeoutSeconds: number | null;
    staleAfterSeconds: number;
    observedAt: Date | null;
    lastSuccessAt: Date | null;
  },
  attempts: Array<{
    status: BackupAttemptStatus;
    startedAt: Date;
    completedAt: Date | null;
  }>,
  now: Date,
) {
  const active = new Set<string>();
  if (!job.enabled) return active;
  const newest = attempts[0];
  if (!newest) return active;
  // A run that has only started proves nothing, so the last finished run decides failure state.
  const latestTerminal = attempts.find((attempt) => attempt.status !== 'running');
  if (job.observedAt && now.getTime() - job.observedAt.getTime() > job.staleAfterSeconds * 1000)
    active.add('stale');
  if (latestTerminal?.status === 'failure') active.add('failure');
  if (job.expectedIntervalSeconds !== null) {
    const dueFrom =
      job.lastSuccessAt ??
      (latestTerminal?.status === 'success'
        ? latestTerminal.startedAt
        : latestTerminal?.completedAt);
    if (
      dueFrom &&
      now.getTime() - dueFrom.getTime() >
        (job.expectedIntervalSeconds + job.gracePeriodSeconds) * 1000
    )
      active.add('overdue');
  }
  if (
    newest.status === 'running' &&
    job.runningTimeoutSeconds !== null &&
    now.getTime() - newest.startedAt.getTime() > job.runningTimeoutSeconds * 1000
  )
    active.add('running_timeout');
  return active;
}

export function sanitizeBackupSummary(value: string | null | undefined): string | null {
  if (!value) return null;
  const sanitized = value
    .replace(/[\u0000-\u001f\u007f]/g, ' ')
    .replace(/\b(?:https?|sftp|ftp):\/\/\S+/gi, '[redacted URL]')
    .replace(/\b[A-Z]:\\(?:[^\s"']+\\?)+/gi, '[redacted path]')
    .replace(/(?:^|\s)\/(?:[^\s/]+\/)*[^\s]*/g, ' [redacted path]')
    .replace(
      /\b(?:token|password|secret|credential|authorization|api[_-]?key)\s*[:=]\s*\S+/gi,
      '[redacted]',
    )
    .replace(/\bBearer\s+\S+/gi, 'Bearer [redacted]')
    .replace(/\bAKIA[0-9A-Z]{16}\b/g, '[redacted credential]')
    .replace(
      /\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b/g,
      '[redacted token]',
    )
    .replace(/\b[A-Za-z0-9+/_=-]{40,}\b/g, '[redacted token]')
    .replace(/\s+/g, ' ')
    .trim();
  return sanitized ? sanitized.slice(0, 300) : null;
}

function parseAttemptStatus(status: string): BackupAttemptStatus {
  if (status === 'running' || status === 'success' || status === 'failure') return status;
  throw new Error(`Unsupported persisted backup attempt status: ${status}`);
}

export async function listBackupJobs(db: Database) {
  return db.query.backupJobs.findMany({ orderBy: [schema.backupJobs.name] });
}

export async function createBackupJob(db: Database, input: BackupJobInput) {
  const [job] = await db.insert(schema.backupJobs).values(input).returning();
  return job;
}

export async function updateBackupJob(db: Database, id: number, input: BackupJobUpdate) {
  return db.transaction(async (tx) => {
    const [job] = await tx
      .update(schema.backupJobs)
      .set({ ...input, updatedAt: new Date() })
      .where(eq(schema.backupJobs.id, id))
      .returning();
    return job;
  });
}

export async function listBackupAttempts(db: Database, jobId: number, limit = 100) {
  return db.query.backupAttempts.findMany({
    where: eq(schema.backupAttempts.jobId, jobId),
    orderBy: [desc(schema.backupAttempts.startedAt), desc(schema.backupAttempts.id)],
    limit,
  });
}

function fingerprint(report: BackupReportInput) {
  return JSON.stringify({
    attemptKey: report.attemptKey,
    status: report.status,
    startedAt: report.startedAt,
    completedAt: report.completedAt ?? null,
    eventAt: report.eventAt,
    durationSeconds: report.durationSeconds ?? null,
    sizeBytes: report.sizeBytes ?? null,
    summary: sanitizeBackupSummary(report.summary),
  });
}

export async function ingestBackupReport(
  db: Database,
  jobSlug: string,
  report: BackupReportInput,
  receivedAt = new Date(),
) {
  return db.transaction(async (tx) => {
    const [job] = await tx
      .select()
      .from(schema.backupJobs)
      .where(eq(schema.backupJobs.slug, jobSlug))
      .for('update');
    if (!job || !job.enabled)
      throw new BackupError(
        'Backup job not found or disabled',
        'BACKUP_JOB_NOT_FOUND',
        job ? 409 : 404,
      );
    const eventFingerprint = fingerprint(report);
    const [event] = await tx
      .insert(schema.backupReportEvents)
      .values({
        eventId: report.eventId,
        jobId: job.id,
        attemptKey: report.attemptKey,
        fingerprint: eventFingerprint,
        receivedAt,
      })
      .onConflictDoNothing()
      .returning({ eventId: schema.backupReportEvents.eventId });
    if (!event) {
      const prior = await tx.query.backupReportEvents.findFirst({
        where: eq(schema.backupReportEvents.eventId, report.eventId),
      });
      if (prior?.jobId === job.id && prior.fingerprint === eventFingerprint) {
        await tx
          .update(schema.backupJobs)
          .set({ observedAt: receivedAt, updatedAt: receivedAt })
          .where(eq(schema.backupJobs.id, job.id));
        return { duplicate: true, jobId: job.id };
      }
      throw new BackupError(
        'Event ID was already used for a different report',
        'EVENT_CONFLICT',
        409,
      );
    }

    const existing = await tx.query.backupAttempts.findFirst({
      where: and(
        eq(schema.backupAttempts.jobId, job.id),
        eq(schema.backupAttempts.attemptKey, report.attemptKey),
      ),
    });
    const eventAt = new Date(report.eventAt);
    const completedAt = report.completedAt ? new Date(report.completedAt) : null;
    const summary = sanitizeBackupSummary(report.summary);
    if (!existing) {
      await tx.insert(schema.backupAttempts).values({
        jobId: job.id,
        attemptKey: report.attemptKey,
        status: report.status,
        startedAt: new Date(report.startedAt),
        completedAt,
        durationSeconds: report.durationSeconds ?? null,
        sizeBytes: report.sizeBytes ?? null,
        summary,
        latestEventId: report.eventId,
        observedAt: eventAt,
      });
    } else if (new Date(report.startedAt).getTime() !== existing.startedAt.getTime()) {
      throw new BackupError(
        'Attempt key cannot be reused with a different start time',
        'ATTEMPT_CONFLICT',
        409,
      );
    } else if (
      existing.status === 'running' &&
      (report.status !== 'running' || eventAt.getTime() > existing.observedAt.getTime())
    ) {
      // A terminal report always ends a running attempt; timestamps may be equal for quick jobs.
      await tx
        .update(schema.backupAttempts)
        .set({
          status: report.status,
          completedAt,
          durationSeconds: report.durationSeconds ?? null,
          sizeBytes: report.sizeBytes ?? null,
          summary,
          latestEventId: report.eventId,
          observedAt: eventAt,
        })
        .where(eq(schema.backupAttempts.id, existing.id));
    }

    const attempt = await tx.query.backupAttempts.findFirst({
      where: and(
        eq(schema.backupAttempts.jobId, job.id),
        eq(schema.backupAttempts.attemptKey, report.attemptKey),
      ),
    });
    const currentNewest = await tx.query.backupAttempts.findFirst({
      where: eq(schema.backupAttempts.jobId, job.id),
      orderBy: [desc(schema.backupAttempts.startedAt), desc(schema.backupAttempts.id)],
    });
    const newestSuccess = await tx.query.backupAttempts.findFirst({
      where: and(
        eq(schema.backupAttempts.jobId, job.id),
        eq(schema.backupAttempts.status, 'success'),
      ),
      orderBy: [desc(schema.backupAttempts.completedAt), desc(schema.backupAttempts.id)],
    });
    const newerSuccess = await tx.query.backupAttempts.findFirst({
      where: and(
        eq(schema.backupAttempts.jobId, job.id),
        eq(schema.backupAttempts.status, 'success'),
        gt(schema.backupAttempts.completedAt, job.lastSuccessAt ?? new Date(0)),
      ),
      orderBy: [desc(schema.backupAttempts.completedAt)],
    });
    const newLastSuccess = newerSuccess
      ? newerSuccess.completedAt
      : (job.lastSuccessAt ?? newestSuccess?.completedAt ?? null);
    const isCurrentAttempt = Boolean(attempt && currentNewest && attempt.id === currentNewest.id);
    const update = {
      ...(isCurrentAttempt
        ? { lastAttemptAt: currentNewest!.startedAt, lastStatus: currentNewest!.status }
        : {}),
      ...(newLastSuccess ? { lastSuccessAt: newLastSuccess } : {}),
      observedAt: receivedAt,
      updatedAt: receivedAt,
    };
    await tx.update(schema.backupJobs).set(update).where(eq(schema.backupJobs.id, job.id));
    await reconcileBackupJob(tx, job.id, new Date());
    return { duplicate: false, jobId: job.id };
  });
}

async function reconcileBackupJob(db: BackupStore, jobId: number, now: Date) {
  const job = await db.query.backupJobs.findFirst({
    where: eq(schema.backupJobs.id, jobId),
  });
  if (!job) return;
  const attemptOrder = [desc(schema.backupAttempts.startedAt), desc(schema.backupAttempts.id)];
  const newestAttempt = await db.query.backupAttempts.findFirst({
    where: eq(schema.backupAttempts.jobId, jobId),
    orderBy: attemptOrder,
  });
  const newestTerminal =
    newestAttempt && newestAttempt.status === 'running'
      ? await db.query.backupAttempts.findFirst({
          where: and(
            eq(schema.backupAttempts.jobId, jobId),
            ne(schema.backupAttempts.status, 'running'),
          ),
          orderBy: attemptOrder,
        })
      : undefined;
  const attempts = [newestAttempt, newestTerminal].filter(
    (attempt): attempt is NonNullable<typeof attempt> => Boolean(attempt),
  );
  if (!job.enabled) {
    const resolved = await db
      .update(schema.backupConditions)
      .set({
        active: false,
        transitionCount: sql`${schema.backupConditions.transitionCount} + 1`,
        resolvedAt: now,
        updatedAt: now,
      })
      .where(
        and(eq(schema.backupConditions.jobId, jobId), eq(schema.backupConditions.active, true)),
      )
      .returning();
    for (const condition of resolved) {
      await recordConditionEvent(
        db,
        jobId,
        condition.kind,
        'disabled',
        condition.transitionCount,
        condition.attemptKey,
        now,
      );
      await resolveConditionIncident(db, jobId, condition.kind, 'monitoring_disabled', now);
    }
    return;
  }
  const desired = backupConditionStates(
    job,
    attempts.map((attempt) => ({
      ...attempt,
      status: parseAttemptStatus(attempt.status),
    })),
    now,
  );
  const current = await db.query.backupConditions.findMany({
    where: eq(schema.backupConditions.jobId, jobId),
  });
  for (const kind of ['failure', 'overdue', 'stale', 'running_timeout']) {
    const active = desired.has(kind);
    const prior = current.find((condition) => condition.kind === kind);
    if (!prior) {
      if (active) {
        const [condition] = await db
          .insert(schema.backupConditions)
          .values({
            jobId,
            kind,
            active: true,
            transitionCount: 1,
            attemptKey: attempts[0]?.attemptKey ?? null,
            openedAt: now,
            updatedAt: now,
          })
          .returning();
        await recordConditionEvent(
          db,
          jobId,
          kind,
          'opened',
          condition!.transitionCount,
          condition!.attemptKey,
          now,
        );
        const incidentId = await openConditionIncident(db, job, kind, now);
        if (kind === 'failure' || kind === 'overdue')
          await enqueueTransition(db, job, condition!, 'opened', incidentId);
      }
      continue;
    }
    if (active === prior.active) continue;
    const transitionCount = prior.transitionCount + 1;
    const [condition] = await db
      .update(schema.backupConditions)
      .set({
        active,
        transitionCount,
        attemptKey: attempts[0]?.attemptKey ?? null,
        openedAt: active ? now : prior.openedAt,
        resolvedAt: active ? null : now,
        updatedAt: now,
      })
      .where(and(eq(schema.backupConditions.jobId, jobId), eq(schema.backupConditions.kind, kind)))
      .returning();
    await recordConditionEvent(
      db,
      jobId,
      kind,
      active ? 'opened' : 'resolved',
      condition!.transitionCount,
      condition!.attemptKey,
      now,
    );
    const incidentId = active
      ? await openConditionIncident(db, job, kind, now)
      : await resolveConditionIncident(db, jobId, kind, 'recovered', now);
    if (kind === 'failure' || kind === 'overdue')
      await enqueueTransition(db, job, condition!, active ? 'opened' : 'recovered', incidentId);
  }
}

const conditionTitles: Record<string, string> = {
  failure: 'backup failed',
  overdue: 'backup overdue',
  stale: 'backup reports stale',
  running_timeout: 'backup running too long',
};

async function openConditionIncident(
  db: BackupStore,
  job: typeof schema.backupJobs.$inferSelect,
  kind: string,
  now: Date,
) {
  const [incident] = await db
    .insert(schema.incidents)
    .values({
      backupJobId: job.id,
      conditionKind: kind,
      severity: kind === 'failure' ? 'critical' : 'warning',
      title: `${job.name} ${conditionTitles[kind] ?? kind}`,
      openedAt: now,
    })
    .onConflictDoNothing()
    .returning({ id: schema.incidents.id });
  return incident?.id ?? null;
}

async function resolveConditionIncident(
  db: BackupStore,
  jobId: number,
  kind: string,
  reason: 'recovered' | 'monitoring_disabled',
  now: Date,
) {
  const [incident] = await db
    .update(schema.incidents)
    .set({ state: 'resolved', resolvedAt: now, resolvedReason: reason })
    .where(
      and(
        eq(schema.incidents.backupJobId, jobId),
        eq(schema.incidents.conditionKind, kind),
        eq(schema.incidents.state, 'open'),
      ),
    )
    .returning({ id: schema.incidents.id });
  return incident?.id ?? null;
}

async function recordConditionEvent(
  db: BackupStore,
  jobId: number,
  kind: string,
  transition: 'opened' | 'resolved' | 'disabled',
  transitionCount: number,
  attemptKey: string | null,
  occurredAt: Date,
) {
  await db
    .insert(schema.backupConditionEvents)
    .values({ jobId, kind, transition, transitionCount, attemptKey, occurredAt })
    .onConflictDoNothing();
}

async function enqueueTransition(
  db: BackupStore,
  job: typeof schema.backupJobs.$inferSelect,
  condition: typeof schema.backupConditions.$inferSelect,
  transition: 'opened' | 'recovered',
  incidentId: number | null,
) {
  const eventType = transition === 'recovered' ? 'recovered' : condition.kind;
  const title =
    transition === 'recovered'
      ? `NEXUS: ${job.name} backup recovered`
      : `NEXUS: ${job.name} backup ${condition.kind === 'overdue' ? 'overdue' : 'failed'}`;
  const message =
    transition === 'recovered'
      ? `${job.name}: backup condition recovered at ${new Date().toISOString()}. Review the latest attempt in NEXUS.`
      : `${job.name}: backup ${condition.kind === 'overdue' ? 'is overdue' : 'attempt failed'} at ${new Date().toISOString()}. Check the configured backup workflow and report its next result to NEXUS.`;
  await db
    .insert(schema.backupNotificationOutbox)
    .values({
      jobId: job.id,
      incidentId,
      conditionKind: condition.kind,
      transitionCount: condition.transitionCount,
      eventType,
      title,
      message,
      priority: transition === 'recovered' ? 3 : condition.kind === 'overdue' ? 4 : 5,
      tags:
        transition === 'recovered'
          ? ['white_check_mark']
          : condition.kind === 'overdue'
            ? ['hourglass']
            : ['warning'],
    })
    .onConflictDoNothing();
}

export async function evaluateBackupJobs(db: Database, now = new Date()) {
  const jobs = await db.query.backupJobs.findMany({
    columns: { id: true },
  });
  let failed = 0;
  for (const job of jobs) {
    try {
      await db.transaction(async (tx) => {
        await tx.execute(sql`SELECT id FROM backup_jobs WHERE id = ${job.id} FOR UPDATE`);
        await reconcileBackupJob(tx, job.id, now);
      });
    } catch {
      failed += 1;
    }
  }
  // Every job is evaluated before reporting, so one bad job cannot hide the others.
  if (failed) throw new Error(`Backup evaluation failed for ${failed} job(s)`);
}

export async function backupOverview(db: Database, now = new Date()) {
  const [jobs, conditions, services] = await Promise.all([
    db.query.backupJobs.findMany({ orderBy: [schema.backupJobs.name] }),
    db.query.backupConditions.findMany({ where: eq(schema.backupConditions.active, true) }),
    db.query.logicalServices.findMany(),
  ]);
  const serviceById = new Map(services.map((service) => [service.id, service]));
  const latestAttempts = jobs.length
    ? await db
        .selectDistinctOn([schema.backupAttempts.jobId])
        .from(schema.backupAttempts)
        .where(
          inArray(
            schema.backupAttempts.jobId,
            jobs.map((job) => job.id),
          ),
        )
        .orderBy(
          schema.backupAttempts.jobId,
          desc(schema.backupAttempts.startedAt),
          desc(schema.backupAttempts.id),
        )
    : [];
  const latestByJob = new Map(latestAttempts.map((attempt) => [attempt.jobId, attempt]));
  return jobs.map((job) => {
    const latestAttempt = latestByJob.get(job.id) ?? null;
    const jobConditions = conditions
      .filter((condition) => condition.jobId === job.id)
      .map((condition) => ({ kind: condition.kind, openedAt: condition.openedAt }));
    const activeKinds = new Set(jobConditions.map((condition) => condition.kind));
    const age = job.observedAt ? now.getTime() - job.observedAt.getTime() : null;
    const status = !job.enabled
      ? 'unknown'
      : !latestAttempt
        ? 'unknown'
        : age !== null && age > job.staleAfterSeconds * 1000
          ? 'stale'
          : latestAttempt.status === 'running' || latestAttempt.status === 'failure'
            ? latestAttempt.status
            : activeKinds.has('overdue')
              ? 'overdue'
              : 'success';
    const service =
      job.logicalServiceId === null ? null : (serviceById.get(job.logicalServiceId) ?? null);
    return {
      ...job,
      status,
      logicalService: service ? { id: service.id, slug: service.slug, name: service.name } : null,
      activeConditions: jobConditions,
      latestAttempt: latestAttempt
        ? {
            ...latestAttempt,
            startedAt: latestAttempt.startedAt.toISOString(),
            completedAt: latestAttempt.completedAt?.toISOString() ?? null,
            observedAt: latestAttempt.observedAt.toISOString(),
          }
        : null,
      lastAttemptAt: job.lastAttemptAt?.toISOString() ?? null,
      lastSuccessAt: job.lastSuccessAt?.toISOString() ?? null,
      observedAt: job.observedAt?.toISOString() ?? null,
      createdAt: job.createdAt.toISOString(),
      updatedAt: job.updatedAt.toISOString(),
    };
  });
}

export async function claimBackupNotifications(
  db: Database,
  now = new Date(),
  limit = 20,
  configured = Boolean(process.env.NTFY_TOPIC),
) {
  return db.transaction(async (tx) => {
    // A crash after the final claim leaves a row that no later claim can pick up.
    await tx
      .update(schema.backupNotificationOutbox)
      .set({ state: 'failed', lastError: 'Delivery failed; bounded retry policy applied' })
      .where(
        and(
          eq(schema.backupNotificationOutbox.state, 'retrying'),
          lte(schema.backupNotificationOutbox.nextAttemptAt, now),
          sql`${schema.backupNotificationOutbox.attempts} >= 5`,
        ),
      );
    if (configured)
      await tx
        .update(schema.backupNotificationOutbox)
        .set({ state: 'pending', nextAttemptAt: now })
        .where(eq(schema.backupNotificationOutbox.state, 'unconfigured'));
    const rows = await tx
      .select()
      .from(schema.backupNotificationOutbox)
      .where(
        and(
          or(
            eq(schema.backupNotificationOutbox.state, 'pending'),
            eq(schema.backupNotificationOutbox.state, 'retrying'),
          ),
          lte(schema.backupNotificationOutbox.nextAttemptAt, now),
          sql`${schema.backupNotificationOutbox.attempts} < 5`,
        ),
      )
      .orderBy(schema.backupNotificationOutbox.id)
      .limit(limit)
      .for('update', { skipLocked: true });
    for (const row of rows) {
      await tx
        .update(schema.backupNotificationOutbox)
        .set({
          attempts: row.attempts + 1,
          state: 'retrying',
          nextAttemptAt: new Date(now.getTime() + 60_000),
        })
        .where(eq(schema.backupNotificationOutbox.id, row.id));
    }
    return rows.map((row) => ({ ...row, attempts: row.attempts + 1 }));
  });
}

export async function completeBackupNotification(
  db: Database,
  id: number,
  result: { state: 'sent' | 'unconfigured' | 'retrying' | 'failed'; error?: string },
  now = new Date(),
) {
  const [current] = await db
    .select()
    .from(schema.backupNotificationOutbox)
    .where(eq(schema.backupNotificationOutbox.id, id))
    .limit(1);
  if (!current) return;
  const attempts = current.attempts;
  const delaySeconds = Math.min(1800, 30 * 2 ** Math.max(0, attempts - 1));
  await db
    .update(schema.backupNotificationOutbox)
    .set({
      state: result.state === 'retrying' && attempts >= 5 ? 'failed' : result.state,
      nextAttemptAt: new Date(now.getTime() + delaySeconds * 1000),
      lastError: result.error ? 'Delivery failed; bounded retry policy applied' : null,
      sentAt: result.state === 'sent' ? now : null,
    })
    .where(eq(schema.backupNotificationOutbox.id, id));
}

/** Delivery counts for backup notices only; see notificationSummary for every subject. */
export async function backupNotificationSummary(db: Database) {
  const rows = await db
    .select({
      state: schema.backupNotificationOutbox.state,
      count: sql<number>`count(*)::integer`,
    })
    .from(schema.backupNotificationOutbox)
    .where(isNotNull(schema.backupNotificationOutbox.jobId))
    .groupBy(schema.backupNotificationOutbox.state);
  const summary = { pending: 0, retrying: 0, unconfigured: 0, failed: 0 };
  for (const { state, count } of rows) {
    if (
      state === 'pending' ||
      state === 'retrying' ||
      state === 'unconfigured' ||
      state === 'failed'
    )
      summary[state] = count;
  }
  return summary;
}

export async function getBackupJob(db: Database, id: number) {
  return db.query.backupJobs.findFirst({ where: eq(schema.backupJobs.id, id) });
}
