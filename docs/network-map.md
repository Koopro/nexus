# Network map

Every node can map the LAN it sits on (Network page, pick the machine at the top). A scan of a /24
takes about 4 seconds and runs every 15 minutes, or on demand:

- **Who is there:** a UDP nudge to every address fills the kernel's ARP table, TCP connects to a
  few common ports catch the rest. No root, no raw sockets, no nmap.
- **What it is:** MAC vendor, open ports, mDNS/Bonjour services, reverse DNS, NetBIOS names and
  SNMP `sysDescr` decide between router, switch, access point, NAS, server, PC, phone, printer,
  TV, smart home device and camera. Machines running Nexus are marked and can be added in one click.
- **How it is wired:** managed switches that answer SNMP v2c report their forwarding tables
  (BRIDGE-MIB / Q-BRIDGE-MIB) and LLDP neighbours, so the map shows which switch port each device
  is plugged into. Unmanaged switches are invisible to any scan; devices behind them are drawn
  under the router with a dashed line.

Devices that disappear stay on the map as offline for 30 days. In Docker, discovery needs
`network_mode: host` (already set in `compose.yaml`).
