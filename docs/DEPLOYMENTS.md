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

Changing `DB_PASSWORD` later does not change it in the database. LightPup does not make backups.

## Environment variables

An application's variables win over its project's. Changes apply from the next deployment.

## Deploy on push

1. Connect GitHub under Settings > Integrations, and set the server URL that GitHub can reach.
2. Pick the repository in the application form. LightPup creates the webhook.

To add the webhook by hand, use `POST <server URL>/api/webhooks/github`, content type JSON, and the secret shown under Integrations. Unsigned requests are rejected.

## Schedules

Five cron fields in UTC: minute, hour, day, month, weekday. As usual, 0 and 7 are Sunday.

## Previews (API only)

`POST /api/applications/:id/previews` with `{"branch": "feature/x", "expires_in_days": 7}` builds a branch and serves it at `<branch>-<id>.preview.localhost`. Expired previews are removed automatically. They use the application's variables, including its database.
