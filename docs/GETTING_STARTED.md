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

- **Rust**: stable toolchain (repo declares `rust-version = "1.80"` in `backend/Cargo.toml`)
- **Node.js**: LTS
- **pnpm**
- **Docker** (optional but recommended): needed to deploy anything on this machine
- **git**, and [Railpack](https://railpack.com) for building repositories without a Dockerfile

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

Expected: the frontend runs on `http://localhost:5173/ui/` and proxies `/api` and `/auth` to `http://localhost:3000` in development.

## First run

- Visit `http://localhost:5173/ui/`
- If this is a fresh database, the UI will guide you through creating the first user.

## Environment variables

See `CONFIGURATION.md`. To try things without touching your normal data, use another directory:

```bash
LIGHTPUP_DATA_DIR=/tmp/lightpup-dev LIGHTPUP_PORT=3000 cargo run
```

## Troubleshooting

- **Frontend loads but API calls fail**
  - Confirm the backend is running on `http://localhost:3000`
  - Confirm the frontend dev server is running on `http://localhost:5173`
  - Check that the frontend dev proxy is enabled (see `frontend/vite.config.ts`)

- **Port already in use**
  - Stop the process using the port or set `LIGHTPUP_PORT` (and the proxy target in `frontend/vite.config.ts`).

## Next

- Development workflows and repo conventions live in `DEVELOPMENT.md`.
- Docs index: `README.md`.
