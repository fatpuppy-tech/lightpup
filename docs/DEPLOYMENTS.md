## Deployments

## Sources

| Source | What happens |
| --- | --- |
| Docker image | Pulled on every deployment. Without a tag, the deployment's version is used (`latest` by default). |
| Git repository | Cloned and built, with Railpack (detects the language) or the repository's Dockerfile. |
| Dockerfile | Pasted into the form and built without other files. |
| Docker Compose | Started with `docker compose up`. Local server only. Variables are available as `${NAME}`. |

## Ports and domains

- **Port** is where the app listens *inside* its container. It is also passed as `PORT`. For Compose, it is the host port the file publishes.
- LightPup picks the host ports itself (from 10000), so any number of apps can use port 80.
- Requests whose host matches the app's **domain** go to the app, whatever the path. Point the domain's DNS record at the LightPup server.
- Applications in the same project reach each other by name: an app called `My API` is `http://my-api:<port>`.
- On remote servers, the app is published on that server's host port and not routed by the proxy.

## What a deployment does

1. Get the image.
2. Start the new container next to the old one.
3. Wait until it is ready: with a **health check path**, until it answers with a 2xx status (up to 15 tries); without one, until it has run for 3 seconds without exiting.
4. Send traffic to it and remove the old container.

If anything fails, the old container keeps running and the log shows the new one's last output. Deployments of one application run one after another.

**Release** runs the exact image of an earlier deployment again. Images of the last 5 deployments are kept. Local server only, and not for Compose.

Remote servers have no second slot: the old container is replaced, with a short interruption.

## Volumes

Data outside volumes is lost with every deployment. Add one `name:/path/in/container` per line under Advanced.

- Apps with volumes are stopped before the new container starts, because two processes writing the same files would damage them. Expect a few seconds of downtime.
- Only named volumes are allowed, not host paths.
- **Deleting an application deletes its volumes and database for good**, including the volumes of a Compose file. The UI asks you to type the name first. Deleting a project (Settings > Danger zone) does this for all its applications. The API does not ask.
- If a remote server cannot be reached at that moment, the container and volumes stay there, and the LightPup log says so.

## What Compose files may do

A Compose file can take over the server, for example by mounting `/`. So by default only settings that stay inside the containers are allowed: images, ports, variables, named volumes, limits, health checks and the like. Refused are, among others, host folders, `privileged`, `devices`, `cap_add`, `network_mode: host`, `build`, volumes and networks of other applications, and settings that read files on the server (`env_file`, `extends`, `include`). The deployment log names what was refused.

- An admin can turn on **Allow access to the server** in the application's settings. When someone who is not an admin changes the file afterwards, an admin has to allow it again.
- Changing *variables* does not end the permission. In a file you allow, do not use them in host paths or images.
- Only the application's and project's variables are available as `${NAME}`, not those of LightPup itself.
- To reach other applications of the project by name, join the project's network: `external: true`, with the name `lightpup-<project id>`.

## Databases

An application can get its own PostgreSQL, MySQL or MariaDB when it is created (local server only). It is reachable only from the project's network. The app receives `DATABASE_URL`, `DB_HOST`, `DB_PORT`, `DB_NAME`, `DB_USER` and `DB_PASSWORD`. Initial variables can refer to them, for apps that expect other names:

```
WORDPRESS_DB_HOST=${DB_HOST}
```

Changing `DB_PASSWORD` later does not change it in the database. See [Backups](#backups).

## Backups

The **Backups** tab of an application backs up its database and all its volumes, now or on a schedule (five fields, UTC). Only applications on the local server are supported.

- Containers that use a volume are paused while it is copied, so the application does not respond during that time. Databases that LightPup manages are dumped without a pause.
- Of the automatic backups, the newest ones are kept (7 by default). Backups you start yourself stay until you delete them.
- **Restore** stops the application, replaces its data and starts it again. The current data is backed up first, and put back if the restore fails. Settings, variables and the deployed version do not change.
- Deleting an application deletes its backups. Download those you need first.

The files are in `LIGHTPUP_BACKUP_DIR/<application id>/<backup id>`: `database.sql.gz` is a plain SQL dump and `<volume>.tar.gz` the content of a volume, so you can also use them without LightPup. They are not encrypted, and without a backup storage they are only on this server.

LightPup copies its own database every day to `LIGHTPUP_BACKUP_DIR/lightpup` and keeps 7 copies. It contains all settings, passwords and keys. To restore one on the same server, stop LightPup, delete `lightpup.db-wal` and `lightpup.db-shm` in the data directory and replace `lightpup.db` with the copy.

### Backup storage

In **Settings > Backup storage**, an admin can set up a bucket of an S3-compatible service (AWS, Cloudflare R2, Backblaze B2, MinIO and others). New backups and the daily copy of LightPup's database are then uploaded as well. The bucket has to exist, and the key needs to read, write, list and delete files in it. Nothing is encrypted by LightPup, so keep the bucket private.

- If an upload fails, the backup on the server is still good. Its entry shows the error and an **Upload again** button.
- Deleting a backup or an application deletes the copies too, including automatic backups beyond the number to keep.
- If the files are missing on the server, **Restore** downloads them.

After losing the server:

1. Install LightPup on a new one, and start and stop it once to create the data directory.
2. Download the newest `lightpup/lightpup-<date>.db` from the bucket. Save it as `lightpup.db` in the data directory, and delete `lightpup.db-wal` and `lightpup.db-shm` there.
3. Start LightPup. Deploy each application, then restore its newest backup in the **Backups** tab.

Backups made after that copy of the database are in the bucket but not listed. You can restore them by hand.

## Environment variables

An application's variables win over its project's. Changes apply from the next deployment.

## Deploy on push

1. Connect GitHub under Settings > Integrations, and set the server URL that GitHub can reach.
2. Pick the repository in the application form. LightPup creates the webhook.

To add the webhook by hand, use `POST <server URL>/api/webhooks/github`, content type JSON, the events *Pushes* and *Pull requests* (for [previews](#previews)), and the secret shown under Integrations. Unsigned requests are rejected.

## Schedules

Five cron fields in UTC: minute, hour, day, month, weekday. As usual, 0 and 7 are Sunday.

## Previews

The **Previews** tab of an application that is built from a repository runs other branches next to it, on this server, each under its own address: `<branch>-<id>.<preview domain>`.

- **Data**: a preview never touches the application's data. Volumes are not copied, and files a preview writes are lost when it is rebuilt. If LightPup manages the application's database, every preview gets an empty one of its own, which survives rebuilds.
- **Variables**: previews get the application's variables. **Preview variables** replace them. Set them for everything a preview must not use, such as an *external* database or live payment keys.
- **Updates**: a push to the branch rebuilds its preview, and deleting the branch deletes it. This needs the webhook described above. If a build fails, the previous one keeps running. A rebuild interrupts the preview for a few seconds.
- **Expiry**: previews are deleted after the time you choose.
- Anyone who knows the address can open a preview.

**Preview pull requests** creates a preview for every pull request opened from now on, and deletes it when the pull request is closed, or 30 days after the last push. Pull requests from forks are ignored: their code would run with your variables. A webhook you added by hand needs the events *Pushes* and *Pull requests*.

### Preview domain

By default, addresses end with `.preview.localhost` and only open on the server itself. To make them public:

1. Create a wildcard DNS record that points to the server: `*.preview.example.com`.
2. Start LightPup with `LIGHTPUP_PREVIEW_DOMAIN=preview.example.com`. Existing previews keep their address; delete them and create them again.

With `LIGHTPUP_HTTPS_PORT` set, every preview gets a certificate within a minute of its first build. Let's Encrypt issues at most 50 certificates per week for a domain and its subdomains. If you need more, put a proxy with a wildcard certificate in front of LightPup.

### API

`POST /api/applications/:id/previews` with `{"branch": "feature/x", "expires_in_days": 7}` creates a preview, or updates the one the branch already has. `POST .../previews/:id/rebuild` builds again, and `DELETE .../previews/:id` deletes.
