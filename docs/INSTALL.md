## Installing on a server

For Linux with systemd, on x86-64 or ARM64, with glibc 2.35 or newer (Ubuntu 22.04, Debian 12 and later). [Docker](https://docs.docker.com/engine/install/) has to be installed.

```bash
curl -fsSL https://github.com/fatpuppy-tech/lightpup/releases/latest/download/install.sh | sudo bash
```

LightPup then runs at `http://<server>:3000`. Create the first account right away, because until then anyone who finds the page can.

### With a domain and HTTPS

Point the domain at the server, open ports 80 and 443, and run:

```bash
curl -fsSL https://github.com/fatpuppy-tech/lightpup/releases/latest/download/install.sh |
  sudo bash -s -- --domain paas.example.com
```

`--preview-domain preview.example.com` also makes [previews](DEPLOYMENTS.md#previews) public. `--help` lists all options.

### What is where

| Path | Content |
| --- | --- |
| `/etc/lightpup/lightpup.env` | Settings, see `CONFIGURATION.md`. Run `sudo systemctl restart lightpup` after a change |
| `/var/lib/lightpup` | Database, certificates and backups |
| `/opt/lightpup` | The program. Replaced by updates |

```bash
systemctl status lightpup
journalctl -u lightpup -f
```

The service runs as the user `lightpup`, which may use Docker and is therefore as powerful as root.

- Its home directory is `/var/lib/lightpup`, so `~/.ssh/id_ed25519` in a server's settings means `/var/lib/lightpup/.ssh/id_ed25519`.
- The terminal and the maintenance commands of a *local* server also run as this user, which has no `sudo` rights. To manage the machine itself, add it as a server that is reached over SSH.
- To build repositories that have no Dockerfile, install [Railpack](https://railpack.com) in a directory such as `/usr/local/bin`.

## Updating

Run the first command again. Your settings and data stay, and applications keep running. LightPup itself, including its proxy, is unavailable for a few seconds.

If the new version does not start, the script puts back the previous version and its database.

## Uninstalling

```bash
curl -fsSL https://github.com/fatpuppy-tech/lightpup/releases/latest/download/install.sh | sudo bash -s -- --uninstall
```

This keeps your data, and the containers of your applications continue to run.

## Moving from a manual start

If you started LightPup by hand before, its data is in `~/.local/share/lightpup`. Stop it, install the service as above, and copy the data:

```bash
sudo systemctl stop lightpup
sudo rm -f /var/lib/lightpup/lightpup.db*
sudo cp -a ~/.local/share/lightpup/. /var/lib/lightpup/
sudo chown -R lightpup:lightpup /var/lib/lightpup
sudo systemctl start lightpup
```
