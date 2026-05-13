# Review Scope

## Target

Privacy/data-collection removal audit for the current GitHub Copilot Codex fork changes. The goal is to verify that normal builds no longer send Codex analytics, telemetry, Statsig, Sentry, feedback uploads, or other data-collection traffic, while preserving explicit user-requested network paths such as GitHub Copilot login, model discovery, inference, and GitHub CLI operations.

## Files

Review all changed files plus repository-wide references to analytics, telemetry, OTEL, Statsig, Sentry, feedback upload, app-server event tracking, and network egress code:

- `README.md`
- `codex-rs/Cargo.toml`
- `codex-rs/Cargo.lock`
- `codex-rs/analytics/**`
- `codex-rs/app-server/src/analytics_utils.rs`
- `codex-rs/app-server/src/request_processors/feedback_processor.rs`
- `codex-rs/core/src/config/mod.rs`
- `codex-rs/core/src/config/otel.rs`
- `codex-rs/core/src/otel_init.rs`
- `codex-rs/feedback/**`
- `codex-rs/otel/**`
- `codex-rs/tui/src/app/background_requests.rs`
- `codex-rs/tui/src/lib.rs`
- `codex-rs/windows-sandbox-rs/src/wfp_setup.rs`
- Any remaining data-collection strings or dependencies discovered by search.

## Flags

- Security Focus: yes
- Performance Critical: no
- Strict Mode: yes
- Framework: Rust

## Review Phases

1. Static string and dependency audit
2. Runtime egress path audit
3. Analytics/telemetry architecture audit
4. Feedback/Sentry removal audit
5. Build/config/docs audit and consolidated report
