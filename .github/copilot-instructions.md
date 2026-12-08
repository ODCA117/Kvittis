# Repository instructions

## Build, test, and run

Rust code is recommended to run with --release flag. Both tests and 
server. If there are failing tests. Does can be run with debugging for more information.
But to increase speed, prefer to use --release builds.
Run Rust commands from the repository root:

```bash
cargo fmt --all
cargo fmt --all -- --check
cargo check --workspace
cargo test -p common
cargo test -p server
```

`test_client` tests are HTTP integration tests and need the server running on port
`3000`. Start it in one terminal, then run the test suite or one named test in
another:

```bash
RUST_LOG=info cargo run -p server -- --db-type sql --data-dir ./data
cargo test -p test_client
cargo test -p test_client --test test_account_sessions logout_revokes_copied_token_but_not_other_logins
```

The newer integration tests accept `KVITTIS_TEST_URL`; some older tests use
`http://localhost:3000` directly.

Frontend commands:

```bash
npm ci --prefix frontend
npm run build --prefix frontend
npm run dev --prefix frontend
```

Vite serves the frontend on port `3001` and proxies `/api` to the server on
`127.0.0.1:3000`.

## Architecture

- The Cargo workspace contains `common` (domain and API types), `server` (Axum
  application and persistence), and `test_client` (HTTP client, integration
  tests, and seed binary). The Svelte 5/Vite frontend is a separate npm project
  in `frontend/`.
- The server request path is route setup in `server/src/main.rs` → domain
  handlers in `server/src/api/` → `AppState` business logic in
  `server/src/state.rs` → the `Store` trait in `server/src/db/mod.rs`. SQLite
  and JSON-file implementations live under `server/src/db/`; SQLite applies
  schema changes from `server/migrations/`.
- `common/src/api/` defines the request and response contracts shared across
  Rust and the frontend. The frontend calls the same action-based endpoints
  through `frontend/src/lib/api.js`; Svelte stores and UI components are under
  `frontend/src/lib/` and `frontend/src/components/`.
- Login creates a persisted account session identified by the JWT's `sid`.
  Authenticated requests validate that session, and logout revokes that login
  without revoking other sessions for the same user.

## Repository conventions

- API requests are serde enums tagged with `"action"` and snake-case values
  (for example, `{"action":"list_for_group", ...}`). When changing a contract,
  keep the corresponding `common/src/api/` type, server handler/state logic,
  and frontend API call in sync.
- Domain API handlers use `ApiResponse<T>`: success serializes as the payload,
  while errors use `{"message":"..."}`. Authentication extractor failures
  currently use a separate `{"error":"..."}` response.
- Authentication and resource authorization are separate: handlers use
  `Claims` for identity, while `AppState` checks access to groups and expenses.
  Preserve membership/ownership checks when changing read or mutation paths.
- Persistence rows store timestamps as Unix milliseconds (`i64`); shared and
  domain types generally expose UTC `DateTime` values. Keep conversions at the
  state/storage boundary consistent.
- Follow the subsystem-specific guidance in
  `.github/agents/rust-backend.agent.md` and
  `.github/agents/svelte-frontend.agent.md` for scoped implementation details.
