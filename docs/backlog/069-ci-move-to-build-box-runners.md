# 069 — Move CI jobs to build-box runners

**Date:** 2026-10-29
**Status:** open
**Origin:** Operator decision 2026-10-29: «остальное не трогать пока что, вместо этого заведи в них задачи на переезд». Live `gh` API audit of hosted runner usage, last 7 days.

## Facts

- `.github/workflows/ci.yml:23` and `.github/workflows/release.yml:13` use `macos-latest`. GitHub macOS runners are never allowed (about 10x cost).
- Darwin targets must be cross-compiled on the Linux build box (cargo-zigbuild), or the job moved to a self-hosted Mac lane.
- No runs in the last 7 days.

## Wanted

Every job runs on the build-box lanes (live box `eu-hetzner-hpc-1`) through the rust-ci skill's `route` job (`~/.claude/skills/rust-ci/references/self-hosted-runner.md`, template `templates/route-runners.sh`; reference implementation: lab `build.yml` `route`). Hosted `ubuntu-latest` stays only as the seconds-long `route` job and the automatic fallback.

Prerequisite: the repo needs a runner set on the box — a commit in srv-ankor-vps `ci-runners/eu-hetzner-hpc-1/runner-sets.conf` (plus a toolchain ARG / `install-tools.sh` case if missing) and a live runner recreate there (owner: srv-ankor-vps devops).

Why: in October 2026 hosted jobs exhausted the Actions budget and blocked the account.

## Scope

- Not doing: no workflow edit in this filing; this is only the request.
- Done when: all jobs are routed as above and a CI run on the box is green.
