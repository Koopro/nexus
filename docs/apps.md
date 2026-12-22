# Apps

The **Apps** page installs well-known apps without any knowledge of Docker, ports or IP addresses.
Pick one, answer a question or two in plain words, and press **Open** when Nexus says it is ready.

| App | What for | Nexus asks |
| --- | --- | --- |
| Jellyfin | films and series | the folder with your films |
| Immich | photos from your phone | a folder for the photos |
| Nextcloud | files, calendar and contacts | a user name and password |
| Home Assistant | smart home | nothing |
| Paperless-ngx | letters and invoices, searchable | a folder for new scans, a user name and password |
| Audiobookshelf | audiobooks and podcasts | the folder with your audiobooks |
| Navidrome | music | the folder with your music |
| FreshRSS | news from your favourite sites | nothing |
| Stirling PDF | working with PDF files | nothing |
| Minecraft Server | a world for friends (Java Edition) | to accept Minecraft's terms |

Installing, stopping and removing apps needs the operator or admin role, and Docker on the machine.
If Docker is missing, the page shows the command that installs it.

## What Nexus does for you

- **Port:** it takes the app's usual port, or the next free one when something else uses it.
- **Folders:** you can click through the folders of the machine or name a new one. System folders
  are left out.
- **Passwords:** where an app needs a password, Nexus suggests a strong one that you can change.
  Write it down: the page shows it only once. Database passwords inside an app are random and
  never shown.
- **Ready means ready:** it says so when the app answers, not when its container has started.
- **Problems:** a full disk, a missing connection or a used port are explained in plain words. The
  full log is under *Technical details*.

Apps such as Jellyfin or Home Assistant let the first visitor create the account, so open them
right after installing.

## Remove an app

*Remove* deletes the app with everything stored in it, after you confirm. Folders you chose
yourself, such as your films or photos, stay. To only pause an app, use *Stop*.

Deleted is deleted, so set up a [backup](backups.md) for what matters.

## For the curious

Each app is an ordinary Compose stack with the app's name. You can open it under *Technical
details*, edit it, and use [automatic updates](updates.md) and backups with it like any other. The
images are the official ones of each project. The list lives in
[`panel/app/utils/appCatalog.ts`](../panel/app/utils/appCatalog.ts), so a new app needs no change
to the Rust code.

An app is reachable for everyone in your home network, like any program on that machine. Don't
forward its port to the internet; use [remote access](remote-access.md) instead. On a rented server,
apps are published for your own Tailscale devices only, and Nexus refuses to install one while the
server is open to the internet.
