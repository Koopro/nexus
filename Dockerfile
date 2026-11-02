FROM node:22-bookworm-slim AS base
ENV PNPM_HOME=/pnpm
ENV PATH=$PNPM_HOME:$PATH
RUN corepack enable
WORKDIR /app
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml tsconfig.base.json prettier.config.mjs ./
COPY apps/api/package.json apps/api/package.json
COPY apps/collector/package.json apps/collector/package.json
COPY apps/web/package.json apps/web/package.json
COPY apps/worker/package.json apps/worker/package.json
COPY packages/contracts/package.json packages/contracts/package.json
COPY packages/database/package.json packages/database/package.json
COPY packages/integrations/package.json packages/integrations/package.json
RUN pnpm install --frozen-lockfile
COPY . .

FROM base AS build
RUN pnpm bundle
RUN NEXUS_STANDALONE=true NEXUS_API_URL=http://api:3001 pnpm --filter @nexus/web build

# Runtime images hold bundled JavaScript only: no package manager, TypeScript, or dev dependencies.
FROM node:22-bookworm-slim AS runtime
ENV NODE_ENV=production
WORKDIR /app

FROM runtime AS api
COPY --from=build /app/dist/api ./dist
COPY --from=build /app/packages/database/drizzle ./drizzle
USER node
CMD ["node", "dist/server.mjs"]

FROM runtime AS worker
COPY --from=build /app/dist/worker ./dist
USER node
CMD ["node", "dist/worker.mjs"]

FROM runtime AS collector
COPY --from=build /app/dist/collector ./dist
USER node
CMD ["node", "dist/nexus-collector.mjs"]

FROM runtime AS web
ENV HOSTNAME=0.0.0.0
ENV PORT=3000
COPY --from=build /app/apps/web/.next/standalone ./
COPY --from=build /app/apps/web/.next/static ./apps/web/.next/static
USER node
CMD ["node", "apps/web/server.js"]
