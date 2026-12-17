#!/bin/sh
# Starts Nexus in a container. On the first start it writes a config with safe defaults into
# the data volume, so `docker compose up -d` needs no preparation. A config mounted at
# /etc/nexus/nexus.toml wins.
set -eu
if [ -z "${NEXUS_CONFIG:-}" ]; then
  if [ -f /etc/nexus/nexus.toml ]; then
    NEXUS_CONFIG=/etc/nexus/nexus.toml
  else
    NEXUS_CONFIG=/var/lib/nexus/nexus.toml
  fi
fi
export NEXUS_CONFIG
if [ "${1:-serve}" = serve ] && [ ! -f "$NEXUS_CONFIG" ]; then
  # NEXUS_ROLE=agent for a machine the hub controls; NEXUS_AGENT_TOKEN presets its token.
  nexus init "${NEXUS_ROLE:-hub}"
fi
exec nexus "$@"
