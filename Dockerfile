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

FROM base AS web
ENV NEXUS_API_URL=http://api:3001
RUN pnpm --filter @nexus/web build
RUN chown -R node:node /app
USER node
CMD ["pnpm", "--filter", "@nexus/web", "start"]

FROM base AS api
USER node
CMD ["sh", "-c", "pnpm --filter @nexus/database migrate && pnpm --filter @nexus/api exec tsx src/server.ts"]

FROM base AS worker
USER node
CMD ["pnpm", "--filter", "@nexus/worker", "exec", "tsx", "src/index.ts"]

FROM base AS collector
USER node
CMD ["pnpm", "--filter", "@nexus/collector", "exec", "tsx", "src/server.ts"]
