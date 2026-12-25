## Configuration

All settings are environment variables, and all are optional.

| Variable | Default | Purpose |
| --- | --- | --- |
| `LIGHTPUP_HOST` | `0.0.0.0` | IP address to listen on |
| `LIGHTPUP_PORT` | `3000` | Port for the dashboard, API and proxy |
| `LIGHTPUP_DATA_DIR` | `~/.local/share/lightpup` | Database, certificates and known SSH hosts |
| `LIGHTPUP_UI_DIR` | `../frontend/dist` | Built dashboard |
| `LIGHTPUP_APP_URL` | `http://localhost:<port>` | Public URL, for OAuth, webhooks and invite links |
| `RUST_LOG` | `info` | Log level |
| `GITHUB_TOKEN` | | Used when no token is saved in the settings |
| `GITHUB_WEBHOOK_SECRET` | generated | Overrides the generated webhook secret |
| `GITHUB_OAUTH_CLIENT_ID`, `GITHUB_OAUTH_CLIENT_SECRET` | | Enable "Connect via OAuth" |
| `GITHUB_OAUTH_BASE_URL` | `LIGHTPUP_APP_URL` | Base of the callback `/auth/github/callback` |
| `BUILDKIT_HOST` | own container | BuildKit used by Railpack |

## HTTPS

LightPup itself only speaks HTTP. Certificates on the Certificates page are stored but not served yet, and requesting one from Let's Encrypt does not work. Put a proxy such as Caddy in front:

```
paas.example.com, app.example.com {
    reverse_proxy localhost:3000
}
```

Keep the original `Host` header (Caddy does so by default), because it decides which application answers. `X-Forwarded-Proto` and `X-Forwarded-For` are passed on to applications. Then set `LIGHTPUP_HOST=127.0.0.1`, so nobody can go around the proxy.

## Roles and permissions

- **admin**: everything, in every project.
- **member**: create projects, manage servers, use the terminal.
- **viewer**: read only.

Members and viewers only see projects they belong to, and their role *in the project* decides what they can change. Whoever creates a project becomes its admin. Single abilities can be added per user: terminal, manage servers, deploy, manage projects, manage members.

Members can open a shell on every server, including the one running LightPup. Give the role only to people you trust with that.

## Security notes

- Access to Docker is as good as root on the host. Do not expose LightPup without HTTPS and strong passwords.
- After 10 failed logins within 5 minutes, that user name is blocked for that address. Behind a proxy, all clients share one address.
- Changing a password ends the user's other sessions.
- The GitHub token and pasted SSH keys are never returned by the API. They are stored unencrypted in the data directory, so protect it and its backups.
- An SSH server's key is remembered on first use, in `known_hosts` in the data directory. If a server is reinstalled, remove its line there.
