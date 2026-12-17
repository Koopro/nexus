# Wake-on-LAN

Nexus can switch on PCs, servers and NAS boxes that sleep or are powered off, with one click or on
a weekly schedule. The **Wake-on-LAN** page lists saved devices; you can also wake any device from
the network map, a machine that does not answer from its page or the overview, and saved devices
from the **Wake-on-LAN** dashboard widget.

## How it works

A "magic packet" (six `0xFF` bytes, then the MAC address sixteen times) goes as a UDP broadcast to
port 9. It only travels within one network, so it has to be sent from a machine in that network:

1. **Send from** set on the device: that machine.
2. **Automatic**: the hub asks every machine for its network map and sends from the one that saw
   the MAC address most recently, else from one with an address in the device's subnet, else
   from the hub itself.

The sending machine broadcasts on its LAN that holds the device's IP (or on every LAN it sits on),
to the subnet's broadcast address and to `255.255.255.255`, three times each.

**Wake up** on a machine that does not answer looks up its MAC address in the network maps (by the
machine's address) and saves it to the list, so waking keeps working after the maps forget it.

## API

| Where | Call | What |
| --- | --- | --- |
| every machine | `POST /api/v1/wake` `{ "mac", "ip"?, "port"? }` | send the packet from this machine |
| hub | `GET /api/wake` | saved devices and the last result of each |
| hub | `POST /api/wake/targets`, `PUT`/`DELETE /api/wake/targets/{id}` | edit saved devices |
| hub | `POST /api/wake/targets/{id}/send` | wake a saved device |
| hub | `POST /api/wake/send` `{ "mac", "ip"?, "via"? }` or `{ "node" }` | wake any device, or a Nexus machine |

Saved devices live in `data_dir/wake.json` on the hub. Schedules are weekdays plus a time, in the
time zone of the browser that saved them (`utc_offset`, like maintenance windows); the hub checks
them every 20 seconds and fires each once, up to 3 minutes late.

## When a device does not wake

- Turn on Wake-on-LAN (also called "Power on by PCI-E", "Wake on Magic Packet") in the BIOS and in
  the network adapter's settings. On Windows, turn off Fast Startup.
- Most devices only wake over a cable, not Wi-Fi.
- Linux: `ethtool -s eth0 wol g` (and make it stick, e.g. with a systemd unit or NetworkManager's
  `802-3-ethernet.wake-on-lan magic`).
- Across routers or VLANs, pick a machine in the device's network under **Send from**.
