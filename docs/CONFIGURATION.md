## Configuration

All settings are environment variables, and all are optional. With the [installer](INSTALL.md), they are in `/etc/lightpup/lightpup.env`.

| Variable | Default | Purpose |
| --- | --- | --- |
| `LIGHTPUP_HOST` | `0.0.0.0` | IP address to listen on |
| `LIGHTPUP_PORT` | `3000` | Port for the dashboard, API and proxy |
| `LIGHTPUP_HTTPS_PORT` | off | Port for HTTPS, usually `443` |
| `LIGHTPUP_DATA_DIR` | `~/.local/share/lightpup` | Database, certificates and known SSH hosts |
| `LIGHTPUP_BACKUP_DIR` | `backups` in the data directory | Backups. Another disk protects against losing this one |
| `LIGHTPUP_UI_DIR` | `ui` next to the program, else `../frontend/dist` | Built dashboard |
| `LIGHTPUP_APP_URL` | `http://localhost:<port>` | Public URL, for OAuth, webhooks and invite links |
| `LIGHTPUP_PREVIEW_DOMAIN` | `preview.localhost` | Previews are served at `<name>.<this domain>`. Needs a wildcard DNS record, see `DEPLOYMENTS.md` |
| `LIGHTPUP_ACME_DIRECTORY` | Let's Encrypt | Another certificate authority that supports ACME |
| `LIGHTPUP_ACME_ROOT` | | PEM file to trust for a private authority |
| `RUST_LOG` | `info` | Log level |
| `GITHUB_TOKEN` | | Used when no token is saved in the settings |
| `GITHUB_WEBHOOK_SECRET` | generated | Overrides the generated webhook secret |
| `GITHUB_OAUTH_CLIENT_ID`, `GITHUB_OAUTH_CLIENT_SECRET` | | Enable "Connect via OAuth" |
| `GITHUB_OAUTH_BASE_URL` | `LIGHTPUP_APP_URL` | Base of the callback `/auth/github/callback` |
| `BUILDKIT_HOST` | own container | BuildKit used by Railpack |

## HTTPS

```bash
LIGHTPUP_PORT=80 LIGHTPUP_HTTPS_PORT=443 LIGHTPUP_APP_URL=https://paas.example.com ./lightpup
```

LightPup then gets a certificate for the dashboard (the host of `LIGHTPUP_APP_URL`) and for the domain of every application and preview on this server, within a minute of setting the domain. Certificates are renewed after two thirds of their life. By turning HTTPS on you accept the [Let's Encrypt terms](https://letsencrypt.org/repository/).

- The domain must point to this server, and **port 80 must be reachable from the internet**: Let's Encrypt checks it. Keep it open for renewals.
- Settings > Certificates shows the state of each domain and why an attempt failed. Failed attempts are repeated after 15 minutes, then ever more slowly, up to once a day. "Try now" does not wait, but Let's Encrypt allows only 5 failures per hour and domain.
- Once a domain has a certificate, HTTP requests for it are redirected to HTTPS.
- Names such as `localhost` or `nas.local` stay on HTTP.
- You can upload your own certificate for a domain. It is never replaced automatically.

The installer sets this up with `--domain`. If you run LightPup by hand, ports below 1024 need a permission. Give it to the binary (again after every update):

```bash
sudo setcap cap_net_bind_service=+ep backend/target/release/lightpup
```

or, in a systemd service, use `AmbientCapabilities=CAP_NET_BIND_SERVICE`.

### Behind another proxy

If Caddy, Traefik or nginx already handles HTTPS, leave `LIGHTPUP_HTTPS_PORT` unset. Keep the original `Host` header, because it decides which application answers, and send `X-Forwarded-Proto` and `X-Forwarded-For`. Set `LIGHTPUP_HOST=127.0.0.1`, so nobody can go around the proxy.

## Roles and permissions

- **admin**: everything, in every project.
- **member**: create projects, manage servers. No terminal, unless an admin adds that permission.
- **viewer**: read only.

Members and viewers only see projects they belong to, and their role *in the project* decides what they can change. Whoever creates a project becomes its admin. Single abilities can be added per user: terminal, manage servers, deploy, manage projects, manage members.

The terminal gives full control of a server, so only admins have it by default. Compose files that reach outside their containers need the permission of an admin too, see `DEPLOYMENTS.md`.

## Security notes

- Access to Docker is as good as root on the host. Do not expose LightPup without HTTPS and strong passwords.
- After 10 failed logins within 5 minutes, that user name is blocked for that address. Behind a proxy, all clients share one address.
- Changing a password ends the user's other sessions.
- The GitHub token and pasted SSH keys are never returned by the API. They are stored unencrypted in the data directory, so protect it and its backups.
- An SSH server's key is remembered on first use, in `known_hosts` in the data directory. If a server is reinstalled, remove its line there.
