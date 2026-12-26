## Development

Docs index: `README.md`. Local run instructions: `GETTING_STARTED.md`.

## Repo layout

- **`backend/`**: Rust (Axum) HTTP API, SQLite via `sqlx`, Docker integration
- **`frontend/`**: React + Vite + TypeScript dashboard
- **`docs/`**: project docs and screenshots
- **`install.sh`**, **`scripts/package.sh`**: installer and the package it installs

### Backend modules (`backend/src/`)

- **`api/`**: HTTP handlers. They return `AppResult<Json<T>>`; `Error` in `lib.rs` decides the status code. Access checks are in `permissions.rs`, input checks in `validate.rs`.
- **`deploy/`**: builds images and runs them locally or over SSH.
- **`db/`**: all SQL, one file per table.
- **`proxy/`**: middleware in front of everything; sends requests for an app's domain to its container.
- **`tls/`**: the HTTPS listener, certificates and their renewal (`acme.rs`).
- **`cron.rs`**: scheduled deployments and cleanup of expired previews.

## Common commands

### Backend

```bash
cd backend

cargo fmt
cargo clippy
cargo test
cargo run
```

### Frontend

```bash
cd frontend

pnpm lint
pnpm test
pnpm dev
pnpm build
```

## API boundary and auth behavior

- Frontend calls the backend through `frontend/src/lib/api.ts`.
- Any **HTTP 401** from the API triggers a global handler that clears auth state and redirects to `/login`.

If you change API contracts (routes, payloads, auth requirements), update **both** backend and frontend in the same change.

## Database + migrations (SQLite / sqlx)

Migrations live in `backend/migrations/`. If you add or change queries that require schema updates, include a migration in the same PR.

Never change a migration that has been released: sqlx compares checksums and refuses to start.

## Tests

`cargo test` runs the real router on a temporary database, without Docker (`backend/tests/common`). Changes to `deploy/` or `docker/` also need a try with real containers. For `tls/acme.rs`, use [Pebble](https://github.com/letsencrypt/pebble), never the real Let's Encrypt: set `LIGHTPUP_ACME_DIRECTORY` and `LIGHTPUP_ACME_ROOT` (`test/certs/pebble.minica.pem`), and `httpPort` in its configuration to `LIGHTPUP_PORT`.

## Releases

1. Set the version in `backend/Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both.
2. Push a tag with the same version: `git tag v0.2.0 && git push origin v0.2.0`.

`.github/workflows/release.yml` then builds the packages for x86-64 and ARM64 and publishes them with `install.sh`. To try the installer with your own build, on a machine you can reset:

```bash
scripts/package.sh
sudo ./install.sh --file dist/lightpup-linux-x86_64.tar.gz
```

## Formatting and linting

- **Rust**: run `cargo fmt` and `cargo clippy` before opening a PR.
- **Frontend**: run `pnpm lint` and `pnpm build` before opening a PR.

## UX notes

- **Onboarding**: Choosing "Local Machine" auto-fills server name (`local-docker`) and address (`localhost`). Empty sections on the dashboard use actionable empty states with buttons (e.g. "New project", "Add server") instead of plain text.
- **Forms**: Login, New Project, and 2FA forms use `autoFocus` on the primary input.
- **Toasts**: Notification toasts include a dismiss button (×) so users can clear them before auto-dismiss.

## Server maintenance (Server detail › Maintenance tab)

For users with **manage servers** permission, each server's detail page includes a **Maintenance** tab where you can:

- **List upgradeable**: Run `apt list --upgradable` to see which packages have updates available. No sudo needed.
- **Package management (apt)**: Run `apt update` and `apt upgrade` on that server (Ubuntu/Debian). Requires sudo access on the target.
- **Docker cleanup**: Run `docker system prune -f` to remove unused containers, networks, and images.

Commands run locally for localhost servers or via SSH for remote servers. A **Console output** panel at the top shows "Running…" while a command executes, then displays the full stdout/stderr when it completes.

### Sudo password

`apt update` and `apt upgrade` require sudo. When you click one of these, a modal prompts for your sudo password so the command can run non-interactively. The password is sent only with that single request and is never logged or stored. Leave the field empty if you have passwordless sudo configured on the target.

## Cursor rules (repo-local)

This repo includes a `.cursor/rules/` ruleset:

- A small **core** rule that always applies (safety + repo conventions)
- File-scoped rules for **frontend TypeScript/React** and **backend Rust/Axum**

If you add new subsystems (e.g. Terraform, Docker Compose), add a focused rule for them instead of bloating the core rule.
