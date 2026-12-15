# Contributing to the platform

Read [AGENTS.md](AGENTS.md) and the workspace web contributor guide. Work on a feature branch from development in a dedicated worktree. Start the [local API](README.md) against private disposable storage.

## Validation

Run from the repository root with the project Cargo cache and target directory configured.

```sh
cargo fmt --manifest-path backend/Cargo.toml --check
cargo test --manifest-path backend/Cargo.toml --locked
cargo build --manifest-path backend/Cargo.toml --locked --release
```

CI also builds the container and exercises backup and restore. The Git hooks enforce the Moyu trailer and run Aislop using npx. Enable them with `git config core.hooksPath .githooks`. Aislop and GitHub automation are separate from the runtime build.

## Changing behavior

- Keep method registration and domain rules together. Add registered methods to [routes.txt](contracts/platform/routes.txt) and check web and mobile call sites. Include successful, unauthorized and stale-write cases.
- Reuse the command and reference helpers in `backend/src/records.rs`. Authenticate at the router and authorize the operation against the current workspace inside the mutation. Resolve signing identities on the server.
- Use `Store::mutate` for related workspace changes. Test failure before publication, operation replay where supported, and restart against a temporary SQLite file. Keep blocking work off async executors.
- Keep private collections outside the [bootstrap contract](contracts/platform/README.md). Validate shared schema changes against both clients. Test scopes, optional fields and deletion semantics.
- Document reset behavior, affected consumers, test evidence and the scope of any unverified integration in the pull request. Update development before promoting to main.
