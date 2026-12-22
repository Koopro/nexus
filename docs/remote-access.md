# Remote access and rented servers

Nexus is made for a home network and should never face the open internet: it can run commands on
your machines. To use it from work, on the road, or with a rented server, Nexus sets up
[Tailscale](https://tailscale.com) for you. That is a private, encrypted network between your own
devices. No router ports are opened, and other people can't see that Nexus is there.

You need a Tailscale account. Its Personal plan is free for non-commercial use.

## Open Nexus from outside

1. In the panel, open **Remote access** and press **Set it up**. Nexus runs Tailscale's own
   installer from tailscale.com on the hub.
2. Press **Sign in** and confirm the hub in your Tailscale account.
3. Install Tailscale on your phone or laptop and sign in with the same account.
4. Open the address the page shows. Apps you installed open the same way.

If you may not install anything on your work PC, use your phone.

Tailscale ends a device's sign-in after 180 days by default, and remote access stops then. The page
shows the date and links to Tailscale's machine list, where *Disable key expiry* prevents it.

Only admins can see and use this page. The hub keeps its own DNS settings.

**Nexus in Docker** can't install programs on the machine. The page shows the command to run there.

**An `allow_from` list** in `nexus.toml` needs the entry `100.64.0.0/10`; the page tells you when it
is missing.

## Add a rented server

Set up remote access first. Then choose **Add a machine**, **Rented server or another place**, and
run the command it shows on the server. It asks you to sign in to Tailscale with the same account,
gets Nexus from your hub and appears in the panel by itself.

On that server, Nexus answers only to your own Tailscale devices, and apps from the Apps page are
published on its Tailscale address only. Devices without Tailscale can't open those apps. Compose
stacks you write yourself publish what you tell them to: on a rented server, put the Tailscale
address in front of the port (`100.x.y.z:8080:80`), because Docker bypasses most firewalls.

## Put the hub itself on a rented server

Run the normal hub installer. When the machine has a public address, it offers to set up Tailscale
first, and the setup link then works on your own devices only. `NEXUS_TAILSCALE=yes` does this
without asking, `NEXUS_TAILSCALE=no` skips it. Some providers put servers behind a private address,
which the installer can't tell from a home network; use `NEXUS_TAILSCALE=yes` there.

Already installed? This makes it private afterwards:

```sh
sudo nexusctl private
```

It connects Tailscale, sets `allow_from = ["100.64.0.0/10"]` and restarts Nexus. An existing
`allow_from` line is replaced, so on a machine at home this also shuts out devices without
Tailscale.

## Without Tailscale

Any VPN into your home network works, for example WireGuard on your router; Nexus needs no settings
for it. An HTTPS reverse proxy works too (see [configuration](configuration.md#security)), but then
the sign-in page is public: turn on two-factor sign-in for every account.
