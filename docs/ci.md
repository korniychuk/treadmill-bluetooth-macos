# CI / Release — agent cheatsheet

Terse map for the AI agent. Two GitHub Actions workflows, both on `macos-latest`.

## Files

- `.github/workflows/ci.yml` — gate on `push: [main]` and `pull_request`, except docs-only changes.
- `.github/workflows/release.yml` — build + publish on `push: tags v*`.
- `scripts/release.sh <ver>` — the **only** sanctioned way to cut a release: bumps
  version, dates the CHANGELOG, commits, tags `v<ver>`, pushes → triggers `release.yml`.

## CI (`ci.yml`) — single `test` job, steps run in order, **fail-fast**

`paths-ignore` (push and PR): `**/*.md`, `docs/**`, `tasks/**`. A docs-only push or PR runs
no CI, so a docs-only head commit may legitimately have no run. Job timeout: 15 min.

1. `actions/checkout@v5`.
2. `bash scripts/test-cli-link.sh` (installer PATH guidance).
3. `dtolnay/rust-toolchain@stable` (with `rustfmt`, `clippy`) → `Swatinem/rust-cache@v2`.
4. `cargo fmt --all --check`   ← **most common breakage**; when it fails, steps 5-7 are `skipped`.
5. `cargo clippy --all-targets -- -D warnings`   ← warnings are errors.
6. `cargo build --verbose`
7. `cargo test --verbose`

`concurrency` has `cancel-in-progress: true` — a newer push to the same ref cancels the
older run (shows up as very short `failure`/cancelled runs; don't confuse with real failures).

## Pre-push mirror — run locally before `git push`, same order CI does

```bash
bash scripts/test-cli-link.sh && \
cargo fmt --all --check && \
cargo clippy --all-targets -- -D warnings && \
cargo build && cargo test
```

If fmt is dirty: `cargo fmt --all` (no `--check`) fixes it. Doing this locally saves a
full CI round-trip, since fmt failing skips everything after it.

## Release (`release.yml`) — on tag `v*`

Job timeout: 30 min. `cargo build --release --verbose` → package a **version-less** tarball
`treadmill-bluetooth-macos-macos-<arch>.tar.gz` (`<arch>` = runner's `uname -m`; stable name so
the README `releases/latest/download/...` one-liner resolves; version lives in the tag/notes).
Contents, under a top dir of the same name: binary, `README.md`, `LICENSE`, `macos/AppIcon.icns`,
`scripts/{install-prebuilt,uninstall-daemon,register-notification-identity,cli-link}.sh`.
`scripts/check-release-archive.sh` verifies the archive, then `softprops/action-gh-release@v3`
publishes it with a fixed body (unsigned-build warning, install steps) plus
`generate_release_notes`. Binary is **unsigned / ad-hoc** (no Apple notarization) → users must
`xattr -d com.apple.quarantine` or build locally.

`release.sh` refuses: not on `main`, uncommitted tracked changes, existing tag, empty CHANGELOG
`[Unreleased]`. It runs `cargo build`, pushes `main` then the tag, and watches the Release run
via `gh` (if installed).

## Watching a run (ship flow)

```bash
gh run list --commit "$(git rev-parse HEAD)" --json databaseId,status,conclusion,url   # empty for a docs-only head
gh run watch <id> --exit-status          # under `timeout`, ~10m budget
gh run view <id> --json jobs --jq '.jobs[].steps[] | "\(.conclusion) | \(.name)"'  # which step failed
gh run view <id> --log-failed            # failing step log
```
