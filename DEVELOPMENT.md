# Development

How to set up the toolchain, dependencies, and linting for Norma, plus a compact reference to the architecture,
commands, and key subsystems. This is the single tech doc. Norma is a runnable skeleton: it ships the foundation
(local database, config store, auth, codegen, tooling) and no business logic — extend it with your own domain.

Norma is a **starting point, not an upstream**. Apps are cloned from this repo and then own their copy of
everything — the `macros/` crates included — and diverge freely. Generic improvements discovered in an app may
occasionally be ported back here at the maintainer's discretion; there is no sync process and no expectation
that copies stay identical.

## Project layout

```text
norma/
├── app/          # React frontend (Vite project root)
│   ├── assets/   # Imported assets; icons/ holds the native app icons (Tauri bundler)
│   ├── public/   # Web assets shown inside the app window
│   ├── components/  # Shared components (ui/ primitives)
│   ├── lib/      # Shared frontend code (i18n, utils, generated API bindings in api/, constants/)
│   ├── pages/    # Pages/features, each with its own locales/ folder
│   └── main.tsx, App.tsx, index.css, i18n.ts, index.html
├── bin/          # Project command executables (setup, dev, build, test, lint, gen-api, release, reset)
├── core/         # Rust backend (Cargo project root)
│   ├── commands/ # #[tauri::command] functions (one module per API surface)
│   ├── models/   # Domain types and enums (helpers only for now)
│   ├── services/ # Tauri-free logic (db, config, vault, biometrics)
│   ├── migrations/  # SQL migrations (the data-model source of truth)
│   ├── templates/   # Jinja templates for the generated lib.rs / bindings.rs / constants
│   └── lib.rs, main.rs, bindings.rs, constants.rs, env.rs, migrations.rs, ts_export.rs
├── macros/       # Proc-macro crate: #[app_command], #[ts_export]
├── macros-core/  # Shared expansion logic for the macros (testable from tests/)
├── tests/        # Integration tests: core/ (Rust), app/ (Vitest), bin/ (pytest)
├── .github/      # CI + release workflows, issue templates
└── config files at the root: package.json, Cargo.toml, vite.config.ts, tsconfig*.json,
    eslint.config.js, .prettierrc*, tauri.conf.json, build.rs, rustfmt.toml, capabilities/
```

Neither `app/` nor `core/` has a `src/` directory — source files sit flat in each. `Cargo.toml` points at
`core/lib.rs`/`core/main.rs` via explicit `[[bin]]`/`[lib]` `path` keys, and Vite's entry (`app/index.html`)
references `/main.tsx` directly. All config files live at the repo root and point at `app/` and `core/` via
explicit paths.

## Setup

Run `bin/setup` once per clone. It performs, in order:

1. **Toolchain** — `asdf install` installs the versions pinned in `.tool-versions` (nodejs, rust, python, uv).
   Requires [asdf](https://asdf-vm.com); the script warns and exits if it is not installed.
2. **Frontend dependencies** — `npm install` at the repo root (`package.json` lives at the root, not in `app/`).
3. **Rust dependencies** — `cargo fetch` pre-fetches crates (Cargo would fetch them on first build anyway).
4. **Python environment** — `uv sync` creates the project environment and installs `pre-commit`, managed with
   [uv](https://docs.astral.sh/uv/), pinned in `pyproject.toml` (`[dependency-groups].dev`) and locked in `uv.lock`.
   Python is used to run `pre-commit`, the codegen templates (Jinja), and the `bin/` test suite (pytest).
5. **Pre-commit hooks** — `uv run pre-commit install` installs the git hooks.

Run pre-commit via `uv run`, which resolves the pinned version from the project environment:

```sh
uv run pre-commit --version
```

## Pre-commit hooks

Hooks are defined in `.pre-commit-config.yaml` at the repo root. `bin/setup` installs them; to do it manually:

```sh
uv run pre-commit install
```

Hooks run automatically on every commit. To run them manually (e.g. before pushing, or on all files):

```sh
uv run pre-commit run --all-files
```

### What the hooks cover

| Hook                                                                   | Tool                            | Scope                                      |
| ---------------------------------------------------------------------- | ------------------------------- | ------------------------------------------ |
| `trailing-whitespace`, `end-of-file-fixer`, `check-yaml`, `check-json` | pre-commit-hooks                | repo hygiene                               |
| `markdownlint-cli2`                                                    | markdownlint-cli2               | Markdown files (config in `pyproject.toml`) |
| `shellcheck`                                                           | ShellCheck                      | `bin/` scripts                             |
| `ruff`, `ruff-format`                                                  | Ruff                            | `bin/` + `tests/bin/` Python               |
| `eslint`                                                               | ESLint                          | `app/` + `tests/app/` TS/React             |
| `prettier`                                                             | Prettier                        | `app/` + `tests/app/` formatting           |
| `cargo-fmt`                                                            | rustfmt (`cargo fmt`)           | `core/` Rust                               |
| `clippy`                                                               | Clippy (`cargo clippy`, manual) | `core/` Rust                               |
| `tsc`                                                                  | TypeScript (`tsc`, manual)      | `app/` + `tests/app/`                      |
| `gen-api-check`                                                        | `bin/gen-api --check`           | generated-file freshness                   |

The `eslint`, `prettier`, `cargo-fmt`, `clippy`, `tsc`, and `gen-api-check` hooks are local `language: system`
hooks — they call the binaries installed in the dev environment (`node_modules` at the repo root, the asdf Rust
toolchain, the uv environment) rather than bundling their own copies. This means they require `bin/setup` to have
been run. The `markdownlint-cli2` and `shellcheck` hooks bundle their own runtimes via pre-commit.

Clippy and `tsc` are `stages: [manual]` hooks — they are skipped by default (on every commit and by
`pre-commit run --all-files`) because they are slower. Run them explicitly with `--hook-stage manual`, or in CI.

## Linting and formatting on demand

Prefer the `bin/lint` wrapper or pre-commit hooks over invoking the raw toolchain commands directly:

```sh
bin/lint                          # run all linters
bin/lint eslint prettier clippy   # run only the named linter(s)
bin/lint --files <path>           # run all default hooks on specific files
bin/lint eslint --files <path>    # run a named linter on specific files
```

The underlying commands, for reference:

Frontend (`app/`):

```sh
npm run lint          # ESLint
npm run format        # Prettier (write)
npm run format:check  # Prettier (check only)
```

Backend (`core/`):

```sh
cargo clippy -- -D warnings
cargo fmt --check
```

Type-checking is covered by `npm run build` (runs `tsc`).

## Commands

The project's key commands are executables under `bin/`. Run them from anywhere — each resolves the repo root
itself.

| Command             | Purpose                                                                  |
| ------------------- | ------------------------------------------------------------------------ |
| `bin/setup`         | Install all repo dependencies (toolchain, npm, cargo, uv, pre-commit)    |
| `bin/dev`           | Dev loop: Vite hot reload + native window (`tauri dev`)                  |
| `bin/build`         | Build the distributable app (`bin/build frontend` / `bin/build backend`) |
| `bin/test`          | Run all test suites (`frontend` / `backend` / `scripts`)                 |
| `bin/lint`          | Run linters (see above)                                                  |
| `bin/gen-api`       | Regenerate registration files, API bindings, and frontend constants     |
| `bin/release 1.2.3` | Bump version, commit, and tag a release                                  |
| `bin/reset`         | Delete the dev config and database (dev only, prompts for confirmation)  |

`bin/dev` and `bin/build` call `bin/gen-api` automatically, so new commands are picked up without running it by
hand. `bin/test` does not regenerate anything. A pre-commit hook (`gen-api-check`) runs `bin/gen-api --check` on
every commit touching the codegen sources (`core/`, the macro crates, `tests/core/`, `bin/gen-api`,
`Cargo.toml`/`Cargo.lock`) or the generated directories: it regenerates everything, compares against the current
files, and restores the generated files afterwards, failing — without leaving modifications — when a generated
file is stale or was hand-edited. Full `bin/gen-api` runs also delete stale generated files (the bindings of a
removed command module, constants of a removed `#[ts_export]` item); hand-written files without the generated
marker (e.g. `app/lib/api/dialog.ts`) are never deleted. Run the check manually with `bin/lint gen-api-check` or
`uv run bin/gen-api --check`.

## Git workflow

New work happens on a feature branch, never directly on `main`:

```sh
git checkout -b my-feature   # branch for new work
bin/setup                    # dependencies are per-clone
```

Commit and push on the feature branch; **never commit or push on `main`**. If you prefer isolated working
directories, git worktrees work too (`git worktree add -b my-feature ../my-feature`) — run `bin/setup` inside
each one, since `node_modules`, `.venv`, and `target/` are per-worktree.

## Architecture

Norma is a Tauri app: a React frontend in `app/` and a Rust backend in `core/` that run in the same process. The
frontend calls Rust commands over Tauri's IPC.

```text
React (app/)  --invoke()-->  Rust command (core/)  -->  SQLite
```

| Layer           | Choice                           | Notes                                                          |
| --------------- | -------------------------------- | -------------------------------------------------------------- |
| Runtime / shell | Tauri 2 (Rust)                   | Native webview, small binaries, `tauri dev` for fast iteration |
| Frontend        | React + TS + Vite + Tailwind     | Fast dev server with hot reload; Tailwind v4 via Vite plugin   |
| Backend         | Rust (in-process Tauri commands) | Runs in the same process as the app; owns domain logic and DB  |
| Database        | SQLite (SQLCipher)               | Local-first standard; single encrypted file, no server         |

Key conventions:

- **Tauri commands** live in `core/commands/` as `#[tauri::command]` functions, usually annotated with
  `#[app_command]` (from `macros/`) which wraps them with dev-only logging (arguments, outcome, duration).
  `core/lib.rs` (the `generate_handler![...]`) and `core/bindings.rs` (the per-module `collect_commands![...]`)
  are **generated** by `bin/gen-api` from the Jinja templates in `core/templates/` — edit `core/commands/`,
  never the generated files.
- **API bindings** are autogenerated with [tauri-specta](https://github.com/specta-rs/tauri-specta): each
  `core/commands/<module>.rs` produces `app/lib/api/<module>.ts`. `app/lib/api/dialog.ts` is hand-written.
- **App-fixed constants** live in Rust as the single source of truth: consts annotated `#[ts_export]` (in
  `core/constants.rs` or `core/models/`) are registered in an `inventory` registry and code-generated to
  `app/lib/constants/<module>.ts` by `bin/gen-api` (via `core/templates/constants.ts.tpl`) — do not hand-edit
  those files, the frontend imports them directly. User-config values are runtime data, read from the
  `get_config` command. Display labels live in the locale files next to the pages that use them.
- **Local-first**: all data lives in a local SQLite file; no backend server, no cloud dependency. Dev and
  production keep separate env-named subdirectories of the OS config/data dirs (`app_config_dir()/<env>/config.json`,
  `app_data_dir()/<env>/<DB_FILE_NAME>`), resolved via `cfg!(dev)` (see `core/env.rs`).

## Data model

The schema is defined by the SQL migrations in `core/migrations/`, applied by `core/migrations.rs` (embedded
via [refinery](https://github.com/rust-db/refinery)). That is the source of truth for tables and relationships.
The skeleton ships a single migration, `V202601010000__api_keys.sql`, creating the `api_keys` table used by the
MCP server (see below) — extend it with your own domain model. See [AGENTS.md](AGENTS.md) for the rule about
consulting before schema changes.

## MCP server

Norma exposes its backend commands to AI models through an in-process **MCP server** (Model Context Protocol, via
[rmcp](https://github.com/modelcontextprotocol/rust-sdk)): Streamable HTTP on `127.0.0.1`, bearer-token auth,
lifecycle tied to the open database. It is **disabled by default**; the user enables it via the `set_mcp_enabled`
command (`mcp_enabled` / `mcp_port` in `config.json`, managed by the `ConfigStore`). The default port is `49200`
(`DEFAULT_MCP_PORT` in `core/constants.rs`) and can be overridden — pick a port unique to your app when building
a suite of apps, each with its own MCP server. The server starts when a database is opened (the `db-opened` event
listener in `core/lib.rs` calls `commands::mcp::on_db_opened`) and stops when it closes; a port change restarts
the listener.

**Tool exposure is marker-based.** Commands in `core/commands/` are wrapped by `#[app_command]` (the
`norma-macros` proc macro; expansion logic lives in `norma-macros-core` so it is unit-testable), which also adds
dev-only call logging. An attribute argument exposes the command as an MCP tool:

- `#[app_command(mcp_read)]` — read-only tool.
- `#[app_command(mcp_write)]` — write tool (requires a write-scope key).
- no argument — not exposed over MCP.

For marked commands the macro generates an args struct (serde + schemars), a JSON-schema fn, a runtime-generic
dispatch fn plus a Wry shim, and an `inventory` registration in `core/mcp/registry.rs` (`ToolRegistration`: name,
doc-comment description, `ToolScope`, schema, dispatch). Tool input schemas thus come from the same serde
attributes as the command parameters. **Async commands cannot take a marker yet**: dispatch is a plain fn pointer
(`McpTool::dispatch`); boxed-future support would touch the macro, that type, and the `call_tool` call site — all
internal. Commands taking `AppHandle` get their body moved into a runtime-generic impl fn so dispatch works for
any tauri runtime.

**Auth** (`core/mcp/auth.rs`) checks the bearer token against the `api_keys` table (migration
`V202601010000__api_keys.sql`). Only the SHA-256 hash of each token is stored — the plaintext is shown once at
creation and never persisted. Keys carry a scope (`read` / `write`; a write key covers read + write):
`list_tools` filters by scope and `call_tool` rejects violations, both failing closed. In dev logs, MCP-dispatched
calls are prefixed `[mcp]` and attributed to the key name (`[mcp:keyname]`).

Key management commands live in `core/commands/api_keys.rs`, server status/toggle in `core/commands/mcp.rs`.
`core/commands/examples.rs` holds two demo commands (one `mcp_read`, one `mcp_write`) so the MCP tests have
something to dispatch — delete the module (and its `mod` line) when your app has real commands to expose. The
settings UI for managing keys and toggling the server is app-specific and not part of the skeleton. Integration
tests: `tests/core/mcp.rs`.

## i18n

The UI is translatable via **i18next** + **react-i18next**. Default language is English (`en`), with English as
fallback (change `lng`/`fallbackLng` in `app/i18n.ts`). Locale files are **co-located** with the code they
translate, one **namespace** per page/feature:

```text
app/pages/welcome/locales/{en,fr}.json   # namespace "welcome"
```

`app/i18n.ts` auto-registers every `**/locales/*.json` under `app/` via `import.meta.glob` — adding a page's
translations requires no change to `i18n.ts`. Components read strings with `useTranslation("namespace")`.

## Theming

Tailwind CSS v4 with design tokens defined as CSS variables in `app/index.css` and mapped into Tailwind's
`@theme` so they generate utilities (`bg-primary`, `text-muted-foreground`, ...). The skeleton ships a neutral
zinc palette — replace it with your app's brand. Prefer the **semantic** tokens (`background`, `surface`,
`foreground`, `muted`, `border`, `primary`, `success`, `danger`, `warning`) so components adapt to light/dark
automatically. Dark mode follows the OS via `prefers-color-scheme` (and a `data-theme` attribute for explicit
overrides). There is no `tailwind.config.js` — v4's Vite plugin auto-detects content. The welcome page
(`app/pages/welcome/Welcome.tsx`) includes a small theme preview (button variants and the semantic
success/warning/danger colors) so the palette is visible at a glance in both light and dark mode.

## UI kit

`app/components/ui/` holds a small set of hand-rolled, shadcn/ui-style components built on Radix primitives,
`class-variance-authority` (CVA) for variants, and `tailwind-merge`. The skeleton ships four primitives
(`button`, `card`, `input`, `spinner`); add more with the shadcn CLI (`npx shadcn@latest add <name>`), which
writes into `app/components/ui/`. Every component accepts a `className` prop (merged last via the `cn()` helper
in `app/lib/utils.ts`) and uses `data-slot` attributes for targeting and testing. Page-scoped components live
next to their page under `app/pages/<page>/`.

## Settings, password, and biometric unlock

User settings live in a single local JSON file (`config.json` in the OS app-config dir), managed by the
`ConfigStore` (`core/services/config.rs`) and exposed via the commands in `core/commands/config.rs`. The `Config`
model holds `db_path`, `language`, `theme`, `password_enabled`, `biometric_enabled`, and an optional `user_name` —
extend it with your own settings.

The app password is **optional**. When set, it gates app access (login) and encrypts the SQLite database via
SQLCipher using **envelope encryption**: a random 32-byte data-encryption key (DEK) encrypts the database, and the
DEK itself is wrapped with a key derived from the password (argon2id, random salt) and stored in a sidecar file
next to the database (`<db file>.key`). Changing the password only re-wraps the DEK — the database is not
re-encrypted. Commands live in `core/commands/auth.rs`; the wrap/unwrap logic in `core/services/vault.rs`; the
low-level SQLCipher operations in `core/services/db.rs`.

**Biometric unlock** (macOS only) complements the password: `core/services/biometrics.rs` gates access with a
Touch ID prompt (LAContext) and then reads the DEK from a plain keychain item; Windows and Linux report
`biometric_unsupported`. Commands live in `core/commands/biometrics.rs`. Password arguments in commands use the
`SecretString` newtype (`core/commands/mod.rs`) so dev command logs redact them.

Database **storage** commands (`core/commands/db.rs`): `inspect_db` (path + encryption status of any DB file),
`open_existing_db` (switch to another DB, prompting for its password if encrypted), and `move_db` (relocate the
current DB, re-encrypting if needed).

The keychain service name is a constant in `core/constants.rs` — **change it when renaming this skeleton** (see
[RENAMING.md](RENAMING.md)). The sidecar file name derives from `DB_FILE_NAME` automatically.

## Renaming this skeleton

See [RENAMING.md](RENAMING.md) for the full checklist of identity touchpoints (crate names, bundle identifier,
constants, workflows, docs) when starting a new app from Norma.
