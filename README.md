# LightPup

> **Warning**: This project is under active development and is not production ready. Use at your own risk.

<img src="docs/screenshot.png" alt="LightPup Dashboard" width="800">

A lightweight, self-hosted PaaS platform built with Rust and React.

## Features

- **Deploy anything that runs in Docker** - images, Git repositories, a pasted Dockerfile or a Compose file
- **Safe deployments** - traffic moves only once the new version is up; earlier versions are one click away
- **App library** - start common apps such as Ghost or WordPress with their database and volumes set up
- **Deploy on push** - signed GitHub webhooks, plus cron schedules
- **Remote servers** - deploy over SSH and open a shell in the browser
- **Preview deployments** - run a branch under its own address (API only for now)
- **Reverse proxy** - route domains to applications, including WebSockets
- **Automatic HTTPS** - free certificates from Let's Encrypt, requested and renewed for you
- **Teams** - roles, project members, fine-grained permissions and two-factor login

## Tech Stack

- **Backend**: Rust with Axum, SQLite
- **Frontend**: React + Vite + TypeScript

## Quick Start

Build the dashboard once, then run the backend, which serves both on port 3000:

```bash
(cd frontend && pnpm install && pnpm build)
(cd backend && cargo run --release)
```

Open `http://localhost:3000` and create the first account. For development, run them separately:

### Backend

```bash
cd backend
cargo run
```

Run tests:
```bash
cd backend
cargo test
```

### Frontend

```bash
cd frontend
pnpm install
pnpm dev
```

Build for production:
```bash
cd frontend
pnpm build
```

## Docs

- **Getting started**: `docs/GETTING_STARTED.md`
- **Deployments**: `docs/DEPLOYMENTS.md`
- **Configuration and security**: `docs/CONFIGURATION.md`
- **Development notes**: `docs/DEVELOPMENT.md`

## License

MIT
