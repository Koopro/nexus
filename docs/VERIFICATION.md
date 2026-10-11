# Post-MVP verification

## Local Docker run (2026-10-11)

The isolated `nexus` Compose project was built and started locally. PostgreSQL and API health checks passed, the web dashboard was reachable only at `127.0.0.1:8780`, and no database port was published.

- Drizzle migrations ran against PostgreSQL and the expected tables and open-incident uniqueness index were verified.
- A disposable in-network HTTP target was monitored by the real worker.
- Two failed checks opened one incident; additional failures did not create another incident.
- The incident acknowledgement endpoint recorded its audit metadata.
- Restoring the target produced a healthy observation and resolved the same incident.
- API restart retained service history and incident state, confirming PostgreSQL persistence.

The disposable HTTP container and test service record were removed. `docker compose down` removed only NEXUS containers and its network; the `nexus_postgres` volume was retained intentionally.

ntfy was intentionally disabled (no topic was configured), so external notification delivery was not exercised.
