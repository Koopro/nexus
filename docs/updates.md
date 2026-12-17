# Automatic container updates

Nexus can keep containers on the newest image by itself, like Watchtower, and roll an update back
when the new version doesn't run. Open a machine and go to **Updates**.

## Policies

Every container gets one of three policies:

| Policy | What happens on a run |
| ------ | --------------------- |
| **Update automatically** | Pull the new image, recreate the container, watch it, roll back if it fails |
| **Only notify** | Say that a new image is there; change nothing (the default) |
| **Off** | Don't look at it |

The policy is taken from, in this order:

1. the label `nexus.autoupdate=auto|notify|off` on the container (Watchtower's
   `com.centurylinklabs.watchtower.enable=false` counts as `off`, so containers you excluded
   there stay excluded),
2. a setting for that container on the Updates page,
3. a setting for its compose stack,
4. the default for the machine.

Stopped containers are never updated. The container Nexus itself runs in is only reported:
it can't replace itself halfway through; update it from the host.

## Schedule

Pick weekdays and a time (in your browser's time zone). Each machine runs its own schedule, so
updates happen while the hub is off too. **Check and update now** runs at once.

A run:

1. asks the registries for every image a container uses (registry logins from Images →
   Registries are used),
2. for each image with a newer version and containers set to update automatically:
   - keeps the old image under a second tag `<tag>-nexus-prev` (with Docker's containerd image
     store an image is gone the moment its tag moves, so this is what makes a rollback possible),
   - pulls the new image,
   - recreates the containers: compose services with `docker compose up -d --no-deps <service>`
     in their stack (Nexus stacks and stacks started elsewhere), other containers with the same
     settings as before,
   - watches them for the chosen time (30 s by default): each must keep running without
     restarting, and a container with a health check must become healthy (up to two more
     minutes while it is starting),
   - if that fails, points the tag back at the old image and recreates the containers again.
     That version is then **held back**: later runs report it but don't install it, until you
     press **Try again** next to the container or a newer version comes out,
   - on success, removes the old image if "Remove the old image" is on (otherwise it stays as
     `<tag>-nexus-prev`).
3. Images that only have containers set to notify are reported once per new version.

Images pinned to a digest (`image@sha256:…`) or built locally can't be checked.

## Notifications

At the bottom of the Updates page, pick the notification channels from Monitoring and which
events to send: a new image is available, containers were updated, an update failed or was rolled
back. This setting is for all machines: the hub reads each machine's update history once a minute
and sends what's new.

## Files and API

- `data_dir/autoupdate.json`: settings and what the scheduler remembers (last run, held back
  versions), per machine.
- `data_dir/autoupdate-history.json`: the last 300 events, per machine.
- `data_dir/update-alerts.json`: notification settings, on the hub.

| Method | Path | |
| ------ | ---- | - |
| GET / PUT | `/api/v1/autoupdate` | Settings, next and last run, every container with its policy |
| POST | `/api/v1/autoupdate/run` | Run now (a job, see `/api/v1/jobs/{id}`) |
| GET | `/api/v1/autoupdate/history?after=N` | Events newer than `N` |
| POST | `/api/v1/autoupdate/release` | `{ "image": "…" }`: try a held back version again |
| GET / PUT | `/api/update-alerts` | Hub: notification channels and events |

Changing settings needs `features.docker_manage` (on by default).

## Moving from Watchtower

Turn on the schedule, set the default to "Update automatically" (or set it per stack), and remove
the Watchtower container. Containers excluded with `com.centurylinklabs.watchtower.enable=false`
stay excluded.
