#!/usr/bin/env bash
# Installs or updates LightPup as a systemd service. See usage() below.
set -euo pipefail

REPO=fatpuppy-tech/lightpup
APP=/opt/lightpup
DATA=/var/lib/lightpup
CONFIG=/etc/lightpup/lightpup.env
UNIT=/etc/systemd/system/lightpup.service
# The previous version and its database, until the new one has started.
ROLLBACK=/var/lib/lightpup-rollback

usage() {
  cat <<'TEXT'
Usage: install.sh [options]

Run it again to update. An existing configuration is never changed.

  --domain NAME          Serve the dashboard at https://NAME (ports 80 and 443).
                         Without it: http://<this server>:3000
  --preview-domain NAME  Serve previews at <preview>.NAME (needs a wildcard DNS record)
  --version TAG          Install this release instead of the newest, e.g. v0.2.0
  --file PATH            Install a package built with scripts/package.sh
  --uninstall            Remove the program. Data and deployed applications stay.
TEXT
}

fail() { echo "Error: $*" >&2; exit 1; }
step() { echo "==> $*"; }

config_value() { sed -n "s/^$1=//p" "$CONFIG" 2>/dev/null | tail -n 1; }

uninstall() {
  step "Removing LightPup"
  systemctl disable --now lightpup 2>/dev/null || true
  rm -f "$UNIT"
  systemctl daemon-reload
  rm -rf "$APP"
  echo "Removed. These are still here:"
  echo "  $DATA (database, certificates, backups) and $CONFIG"
  echo "  the containers and volumes of your applications: docker ps -a --filter name=lightpup"
}

check_system() {
  command -v systemctl > /dev/null || fail "this system does not use systemd. See docs/GETTING_STARTED.md for running LightPup without it."
  command -v docker > /dev/null || fail "Docker is missing. Install it (https://docs.docker.com/engine/install/) and run this again."
  docker info > /dev/null 2>&1 || fail "Docker is installed but not running. Try: systemctl start docker"
  getent group docker > /dev/null || fail "there is no \"docker\" group, which LightPup needs for access to Docker"
  docker compose version > /dev/null 2>&1 || echo "Note: without the Docker Compose plugin, Compose applications cannot be deployed."
  command -v git > /dev/null || echo "Note: without git, applications cannot be built from repositories."
  command -v ssh > /dev/null || echo "Note: without ssh, applications cannot be deployed to other servers."
}

# Puts the package into $1 and unpacks it there.
fetch() {
  local dir=$1 name base
  name="lightpup-linux-$(uname -m).tar.gz"
  if [ -n "$file" ]; then
    cp "$file" "$dir/$name"
  else
    case "$(uname -m)" in
      x86_64 | aarch64) ;;
      *) fail "there is no package for $(uname -m)" ;;
    esac
    base="https://github.com/$REPO/releases/latest/download"
    [ -z "$version" ] || base="https://github.com/$REPO/releases/download/$version"
    step "Downloading $base/$name"
    curl -fsSL --retry 3 -o "$dir/$name" "$base/$name" || fail "the download failed"
    curl -fsSL --retry 3 -o "$dir/$name.sha256" "$base/$name.sha256" || fail "the download failed"
    (cd "$dir" && sha256sum --check --quiet "$name.sha256") || fail "the package is damaged"
  fi
  tar -C "$dir" --no-same-owner -xzf "$dir/$name"
  "$dir/lightpup/lightpup" --version || fail "the program does not run on this system"
}

write_config() {
  if [ -e "$CONFIG" ]; then
    [ -z "$domain$preview_domain" ] || echo "Note: $CONFIG exists, so --domain and --preview-domain are ignored. Edit the file instead."
    return
  fi
  mkdir -p "$(dirname "$CONFIG")"
  {
    echo "# All settings: https://github.com/$REPO/blob/main/docs/CONFIGURATION.md"
    echo "# After a change: systemctl restart lightpup"
    echo "LIGHTPUP_DATA_DIR=$DATA"
    if [ -n "$domain" ]; then
      echo "LIGHTPUP_PORT=80"
      echo "LIGHTPUP_HTTPS_PORT=443"
      echo "LIGHTPUP_APP_URL=https://$domain"
    else
      echo "LIGHTPUP_PORT=3000"
    fi
    [ -z "$preview_domain" ] || echo "LIGHTPUP_PREVIEW_DOMAIN=${preview_domain#\*.}"
  } > "$CONFIG"
  # Secrets such as GITHUB_TOKEN may be added. systemd reads it as root.
  chmod 600 "$CONFIG"
}

write_unit() {
  cat > "$UNIT" <<UNIT
[Unit]
Description=LightPup
After=network-online.target docker.service
Wants=network-online.target

[Service]
User=lightpup
SupplementaryGroups=docker
EnvironmentFile=$CONFIG
ExecStart=$APP/lightpup
WorkingDirectory=$DATA
# For ports 80 and 443.
AmbientCapabilities=CAP_NET_BIND_SERVICE
PrivateTmp=true
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
}

is_up() {
  local host port
  host=$(config_value LIGHTPUP_HOST)
  case $host in '' | 0.0.0.0) host=127.0.0.1 ;; esac
  port=$(config_value LIGHTPUP_PORT)
  for _ in $(seq 30); do
    # The Host header keeps the request from being redirected or sent to an application.
    if [ "$(curl -fs -m 2 -H 'Host: localhost' "http://$host:${port:-3000}/health" 2>/dev/null)" = OK ]; then
      return 0
    fi
    sleep 1
  done
  return 1
}

# The new version may have changed the database, which the old one then refuses to open.
roll_back() {
  systemctl stop lightpup || true
  rm -rf "$APP"
  cp -a "$ROLLBACK/app" "$APP"
  if [ -e "$ROLLBACK/lightpup.db" ]; then
    rm -f "$data_dir"/lightpup.db{,-wal,-shm}
    cp -p "$ROLLBACK"/lightpup.db* "$data_dir/"
  fi
  systemctl start lightpup
  is_up || fail "the previous version does not start either. Its program and database are in $ROLLBACK."
  rm -rf "$ROLLBACK"
}

install_app() {
  local package=$1 update=false
  data_dir=$(config_value LIGHTPUP_DATA_DIR)
  data_dir=${data_dir:-$DATA}
  first=true
  [ ! -e "$data_dir/lightpup.db" ] || first=false
  if [ -x "$APP/lightpup" ]; then
    update=true
    step "Stopping the current version"
    systemctl stop lightpup || true
    rm -rf "$ROLLBACK"
    mkdir -m 700 "$ROLLBACK"
    if [ -e "$data_dir/lightpup.db" ]; then
      cp -p "$data_dir"/lightpup.db* "$ROLLBACK/"
    fi
    mv "$APP" "$ROLLBACK/app"
  fi
  mv "$package" "$APP"
  chown -R root:root "$APP"
  chmod -R u=rwX,go=rX "$APP"

  step "Starting"
  systemctl enable --quiet lightpup
  systemctl restart lightpup
  if is_up; then
    rm -rf "$ROLLBACK"
    return
  fi
  journalctl -u lightpup -n 20 --no-pager >&2 || true
  if $update; then
    step "The new version did not start. Going back to the previous one"
    roll_back
    fail "the update failed, see the log above. The previous version is running again."
  fi
  fail "LightPup did not start, see the log above. After fixing $CONFIG: systemctl restart lightpup"
}

main() {
  domain='' preview_domain='' version='' file='' remove=false
  while [ $# -gt 0 ]; do
    case $1 in
      --domain | --preview-domain | --version | --file)
        [ $# -ge 2 ] && [ -n "$2" ] || fail "$1 needs a value"
        case $1 in
          --domain) domain=$2 ;;
          --preview-domain) preview_domain=$2 ;;
          --version) version=$2 ;;
          --file) file=$2 ;;
        esac
        shift 2
        ;;
      --uninstall) remove=true; shift ;;
      -h | --help) usage; exit ;;
      *) usage >&2; fail "unknown option $1" ;;
    esac
  done
  [[ "$domain$preview_domain" =~ ^[A-Za-z0-9.*-]*$ ]] || fail "a domain looks like paas.example.com, without https://"
  [ "$(id -u)" = 0 ] || fail "run this as root, for example with sudo"
  if $remove; then uninstall; exit; fi

  check_system
  # Not in /tmp, which may forbid running programs. Same file system as $APP, so moving is instant.
  mkdir -p "$(dirname "$APP")"
  work=$(mktemp -d "$APP.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  fetch "$work"

  id lightpup > /dev/null 2>&1 || useradd --system --user-group --home-dir "$DATA" --shell /usr/sbin/nologin lightpup
  install -d -o lightpup -g lightpup -m 700 "$DATA"
  write_config
  write_unit
  install_app "$work/lightpup"

  local url port
  url=$(config_value LIGHTPUP_APP_URL)
  port=$(config_value LIGHTPUP_PORT)
  echo
  echo "LightPup is running: ${url:-http://$(hostname -I | awk '{print $1}'):${port:-3000}}"
  ! $first || echo "Open it now and create the first account: until then, anyone who finds it can."
  echo "Settings: $CONFIG    Log: journalctl -u lightpup -f"
}

# In a function, so an interrupted download never runs half a script.
main "$@"
