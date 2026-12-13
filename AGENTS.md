# Working on Ostrata

Agents manage this repository end to end, including implementation, verification, commits, pushes to `main` and GitHub Releases. Follow any narrower scope the user gives for a task.

## Main branch

- Inspect the working tree and fetch `origin` before starting. Work directly on `main` by default. Fast-forward when possible and preserve unrelated local changes.
- Keep commits focused. Review the staged diff, commit the completed work and push to `origin/main`. Verify the remote contains the commit. Never force-push shared history.
- After changes, automatically install the latest verified Ostrata build on the development machine and confirm the installed binary matches that build.
- Keep the README short and user-facing. Put maintenance instructions here.
- Omit AI attribution from commits, PRs, issues and comments. Store PR media on the `pr-assets` branch and link to it.

## Development and verification

The desktop and CLI share skill discovery, editing and sync. Keep UI dependencies behind the `desktop` feature. Test filesystem, sync and scheduler changes with temporary homes and local remotes, away from real user data.

Run checks appropriate to the change. For documentation, check links and run `git diff --check`. For code changes, use the pinned Rust toolchain and run the following before release.

```sh
cargo fmt --check
cargo test --locked --no-default-features
cargo test --release --locked
cargo clippy --release --all-targets --locked -- -D warnings
```

## Releases

Keep GitHub Releases current by publishing a stable release for every meaningful change to `main`, including user-facing fixes and features. Skip releases for documentation and maintenance changes that leave the shipped app unchanged.

1. Check the latest published release, remote tags and package version. Choose the next stable semantic version unless the user specified one. Bump the package version in `Cargo.toml`, run `cargo check` to refresh `Cargo.lock` and review both files before running the release checks.
2. Commit and push the verified changes to `main`. Confirm the intended commit is on `origin/main` and the tag is unused. Tag that commit as `vX.Y.Z` matching the package version and push only that tag.
3. Monitor the [release workflow](.github/workflows/release.yml) through publication. It builds desktop and CLI binaries for Linux x86-64, Windows x86-64 and both Mac architectures. A push to `main` alone does not publish an update.
4. Verify the latest stable GitHub Release points to the intended tag and includes all eight binaries with SHA-256 digests. Keep asset names compatible with `src/update.rs`. Report the release URL and any failed or unverified checks.

Retry transient failures on the same commit. If a fix requires code changes, publish a new patch version. Never move a published tag or overwrite released binaries.
