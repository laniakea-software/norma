# Norma

![CI](https://github.com/laniakea-software/norma/actions/workflows/ci.yml/badge.svg)
![License](https://img.shields.io/github/license/laniakea-software/norma)
![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey)
![Local-first](https://img.shields.io/badge/local--first-no%20cloud-4c1)

Norma is a **runnable skeleton for local-first desktop apps** — the shared foundation of the Laniakea app suite.
It is a working Tauri 2 + React + Rust + SQLite application with no business logic: a welcome page, an encrypted
local database, a config store, and all the tooling (codegen, linting, tests, CI, releases) already wired up.
Start a new app from it, then add your own domain.

## What's included

- **Local-first foundation** — SQLCipher-encrypted SQLite with embedded migrations, and an optional app password
  (envelope encryption: random DEK, password-wrapped sidecar key file) with optional Touch ID unlock on macOS
- **Config store** — local JSON config (db path, language, theme, password/biometric flags) with atomic writes
- **Codegen** — `bin/gen-api` generates the Tauri command registration, TypeScript API bindings, and frontend
  constants from the Rust sources
- **Proc macros** — `#[app_command]` (dev-only command logging) and `#[ts_export]` (Rust consts → TS constants)
- **Tooling** — asdf-pinned toolchain, `bin/` scripts (setup, dev, build, test, lint, release, reset), pre-commit
  hooks, CI and release workflows
- **Cross-platform** — macOS, Windows, Linux

## Getting started

Prerequisites: [asdf](https://asdf-vm.com/).

```sh
bin/setup   # install the pinned toolchain + all dependencies
bin/dev     # run the dev loop with hot reload
```

The app opens on a welcome page that reads the database status through a generated Tauri command and previews the
theme (button variants, semantic colors) — working examples to copy when adding your own features.

To rename this skeleton into your own app, follow [RENAMING.md](RENAMING.md).

## Documentation

- [DEVELOPMENT.md](DEVELOPMENT.md) — setup, architecture, commands, conventions
- [AGENTS.md](AGENTS.md) — guidance for AI coding agents
- [RENAMING.md](RENAMING.md) — checklist for renaming this skeleton into your own app

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

See [SECURITY.md](SECURITY.md) to report a vulnerability privately.

## License

[AGPL-3.0](LICENSE)
