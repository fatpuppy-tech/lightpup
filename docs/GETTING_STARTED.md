## Getting started (local development)

LightPup is a Rust (Axum) backend + React (Vite) frontend.

## Contents

- **Prerequisites**
- **Run the backend**
- **Run the frontend**
- **First run**
- **Environment variables**
- **Troubleshooting**

## Prerequisites

- **Rust**: stable toolchain (repo declares `rust-version = "1.75"` in `backend/Cargo.toml`)
- **Node.js**: LTS
- **pnpm**
- **Docker** (optional but recommended): used by some deploy/proxy workflows

## Run the backend

From the repo root:

```bash
cd backend
cargo run
```

Expected: the backend listens on `http://localhost:3000` (binds `0.0.0.0:3000` by default).

## Run the frontend

In a second terminal:

```bash
cd frontend
pnpm install
pnpm dev
```

Expected: the frontend runs on `http://localhost:5173` and proxies `/api` to `http://localhost:3000` in development.

## First run

- Visit `http://localhost:5173`
- If this is a fresh database, the UI will guide you through creating the first user.

## Environment variables

These are commonly used in development; see the backend/frontend code for the authoritative list.

- **`LIGHTPUP_APP_URL`**: public URL used when generating invite links (defaults to `http://localhost:5173`)
- **`GITHUB_TOKEN`**: optional token used by some GitHub/deploy flows
- **`GITHUB_OAUTH_CLIENT_ID` / `GITHUB_OAUTH_CLIENT_SECRET` / `GITHUB_OAUTH_BASE_URL`**: optional GitHub OAuth config
- **`GITHUB_WEBHOOK_SECRET`**: optional secret for validating GitHub webhooks

## Troubleshooting

- **Frontend loads but API calls fail**
  - Confirm the backend is running on `http://localhost:3000`
  - Confirm the frontend dev server is running on `http://localhost:5173`
  - Check that the frontend dev proxy is enabled (see `frontend/vite.config.ts`)

- **Port already in use**
  - Stop the process using the port or change the port in the relevant service configuration.

## Next

- Development workflows and repo conventions live in `DEVELOPMENT.md`.
- Docs index: `README.md`.
