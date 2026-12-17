# Changelog

## Unreleased

- Network map: every node discovers the devices on its LAN (ARP sweep, TCP probes, mDNS, reverse
  DNS, NetBIOS, SNMP) and the panel draws them as an interactive tree with pan, zoom and drag.
  Managed switches reveal which port each device is on (forwarding tables and LLDP). New and
  offline devices are highlighted, and found Nexus agents can be added as machines in one click.
  Configure under `[discovery]` in nexus.toml.

## 2.0.0-alpha.1

Rewrite in Rust and Nuxt. Nexus now controls machines instead of only observing them.

- Rust agent: live host stats, Docker container control, log streaming, interactive container
  consoles, optional host shell and power control.
- Hub mode: one panel controls several machines (server, Raspberry Pi, NAS) through a proxy that
  keeps each node's token server-side.
- Nuxt 4 + Nuxt UI panel with overview, node dashboards, containers, xterm.js terminals and node
  management.
- systemd install script, Docker image and CI for amd64 and arm64.

The TypeScript 1.0.0-rc.1 release remains on branch `release/1.0`.
