# Architecture

NEXUS is a pnpm modular monolith. `apps/web` is a Next.js dashboard and contains no database access. `apps/api` owns REST routes, validation, audit records, and service/incident queries. `apps/worker` executes scheduled health checks. Shared request types live in `packages/contracts`; schema, migration and data operations live in `packages/database`; external notification code lives in `packages/integrations`.

```
Browser -> web (Next.js) -> api (/api/v1) -> PostgreSQL
                                      ^          ^
                                      |          |
                             worker -- health observations
```

The worker selects due checks, makes bounded outbound requests, then locks the corresponding service row while persisting each result transactionally. A partial unique index permits only one open incident per service, preventing duplicated alerts during prolonged outages. Recovery resolves that same incident.

### API conventions

- Versioned paths begin `/api/v1`.
- Input uses Zod schemas; errors use `{ error: { code, message, details? } }`.
- `/healthz` reports process health and `/readyz` verifies database reachability.
