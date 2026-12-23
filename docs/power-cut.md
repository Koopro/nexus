# Clean shutdown in a power cut

A UPS keeps your machines running on battery for a few minutes. Nexus can use that time to shut them
down in order, so no disk or database is cut off while writing. Open **Power cut** under *Tools*
(admins only).

## What you need

- A UPS connected to something that shares its state with **NUT** (Network UPS Tools). A Synology
  (*Control Panel → Hardware & Power → UPS → Enable network UPS server*) or QNAP has this built in.
  Any Linux machine can do it with the package `nut`. On a NAS, allow the hub's address there.
- On every machine that should shut down, `power = true` under `[features]` in its `nexus.toml`, then
  `sudo systemctl restart nexus`.
- The hub, the network switch and the NUT server must be on the UPS too. Otherwise the hub can't
  reach anything once the power is gone.

## Set it up

1. Enter the address and the name of the UPS (`ups` on a Synology, `qnapups` on a QNAP). User name and
   password are needed only if your NUT server asks for them.
2. **Test** reads the UPS once and shows battery, runtime and load.
3. Pick the machines and their order, and when to start: after some minutes on battery, below a
   battery percentage, or whichever comes first. A UPS that reports a low battery always starts it.
4. Choose who gets messages and turn on **Watch the UPS**.

## What happens

Nexus asks the UPS every 15 seconds. When the power goes, a message goes out. When it is time, Nexus
shuts down one machine after the other and waits for each, at most 90 seconds. The hub always goes
last. When the power comes back in between, it stops, and machines that are still on stay on.

If the UPS can't be read for 2 minutes, you get a message, and nothing is shut down because of it.

Nexus doesn't switch anything on again. Set *Restore on AC power loss* in the BIOS, or use
[Wake-on-LAN](wake-on-lan.md). It also doesn't switch off the UPS.

Test it once with the plug pulled before you rely on it. Settings are in `data_dir/ups.json` (mode
0600); the password is never sent back to the browser.
