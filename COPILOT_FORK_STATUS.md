# Codex Copilot Fork Status

This repository is a work-in-progress fork of OpenAI Codex CLI that adds a
GitHub Copilot-backed provider and removes or disables Codex data collection.

## Current state

- GitHub Copilot auth/provider work is mostly implemented:
  - `codex login --github-copilot`
  - optional `--github-enterprise-url`
  - stored Copilot auth separate from OpenAI/ChatGPT auth
  - built-in `github-copilot` provider metadata
  - Copilot bearer headers and Enterprise API base URL routing
  - Copilot `/models` parsing and vision request header support
- Privacy/data-collection work is partially complete:
  - analytics client construction is disabled
  - OTEL provider construction is disabled
  - Statsig/Sentry/feedback upload paths are disabled
  - feedback UI copy is being changed to reflect disabled upload
  - Bazel BuildBuddy egress was moved out of default `common` config into explicit `--config=remote`
- A five-agent privacy audit was run. Normal CLI/TUI/app-server runtime egress passed, but the audit found remaining hardening work around dormant exporter code, generated schemas, feedback protocol surface, stale lock metadata, and tests that still preserve old behavior.

## Last validation before pausing

Earlier successful checks:

- `cargo check -p codex-cli`
- `cargo test -p codex-api github_copilot -- --nocapture`
- `cargo test -p codex-model-provider github_copilot -- --nocapture`
- `cargo test -p codex-login github_copilot -- --nocapture`
- focused Copilot image-input tests
- static scans for Sentry/Statsig endpoint markers

After the privacy audit, additional hardening edits were started but not fully
validated. A config schema regeneration attempt failed once because
`codex-rs/otel/src/metrics/client.rs` was missing `use tracing::debug;`; that
import has been added, but schema regeneration/build/tests were not rerun before
pausing.

## Important pause notes

- `codex-rs/target` was deleted to recover disk space. This removed only Rust
  build artifacts; Cargo will recreate it on the next build.
- The machine had roughly 5 GB free before cleanup and roughly 34 GB free after
  deleting `codex-rs/target`.
- The current source tree should be treated as WIP. In particular:
  - rerun `cargo run -p codex-core --bin codex-write-config-schema -- --out config.schema.json`
  - rerun `cargo update` or the repo's dependency-lock workflow after the OTEL dependency removal
  - rerun `just bazel-lock-update` and `just bazel-lock-check` if Bazel tooling is available
  - run `just fmt`
  - run focused tests for `codex-otel`, `codex-feedback`, `codex-core`, `codex-tui`, and `codex-cli`
  - review/update generated app-server protocol schemas if the feedback upload API is removed rather than only disabled

## Suggested resume order

1. Finish privacy hardening compile fixes.
2. Regenerate config schema and lockfiles.
3. Decide whether to fully remove `feedback/upload` from app-server protocol or keep a disabled compatibility stub.
4. Run formatting and focused tests.
5. Run a final static scan for `sentry`, `statsig`, `opentelemetry-otlp`, `feedback/upload`, and BuildBuddy defaults.
6. Perform live Copilot login/inference validation with a paid Copilot account.
