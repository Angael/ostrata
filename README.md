# Ostrata

A native dark workspace for managing coding-agent skills and global prompts. Built in Rust with GPUI Kit. The desktop app and headless CLI share the same discovery, editing and sync code.

## Install

Install Rust with rustup, a C/C++ toolchain and Git. The checkout pins the Rust toolchain. A desktop build also needs the native development packages for GPUI on your platform. On Linux, install pkg-config, Clang, fontconfig, X11/XCB, Wayland and xkbcommon development packages. Desktop notifications use notify-send.

```sh
git clone https://github.com/Angael/ostrata.git
cd ostrata
./install.sh
ostrata
```

On Linux the installer adds Ostrata to your applications menu and installs a user-local command. On macOS it installs the command. Add `~/.local/bin` to PATH if needed. On Windows run `cargo install --locked --path .` in the checkout and launch `ostrata ui`. Windows symlinks require Developer Mode or appropriate privileges.

For a headless Linux machine use `./install.sh --cli` to skip GPUI entirely. You can also build with `cargo build --release --locked --no-default-features` and copy the executable to a compatible system. There is no browser, web server or separate runtime to install.

## Automatic updates

Release builds check GitHub in the background on launch when the last check was at least six hours ago. An open desktop app also checks hourly whether an update check is due. New stable versions replace the executable on disk. Restart the app to use the update. A closed app checks next time you run it. Existing installations need one manual reinstall from the updated source to get this feature.

Run `ostrata update` to check immediately and see any errors. Set `OSTRATA_NO_UPDATE=1` to disable background checks, including for custom builds. Updates require curl, a writable installation directory and access to GitHub. Ostrata checks the download against GitHub's SHA-256 digest before replacing the matching desktop or CLI binary. The workflow builds for x86-64 Linux (Ubuntu 24.04 environment), x86-64 Windows, and Intel and Apple Silicon Macs. Other platforms need manual builds.

### Publishing a version

Bump the package version in Cargo.toml, run `cargo check` to refresh Cargo.lock, and commit both files. Push the commit and a matching stable tag, for example `git tag v0.2.1 && git push origin v0.2.1`. GitHub Actions builds both editions and creates a GitHub Release after all platforms succeed. Ordinary branch pushes do not trigger updates.

## Daily use

- **Skills** shows which providers can see each skill. Search by name, description, provider or tag. Use the switch to enable or disable a skill across providers sharing that source. This renames the entry file between `SKILL.md` and `SKILL.md.ostrata-disabled`. The choice stays local. Independent copies remain separate.
- **Prompts** edits global Markdown instructions. Missing files are created on save. Save with Ctrl+S or Command+S. Ostrata checks for external edits before writing.
- **Link to** creates a provider symlink to the current skill folder or prompt file. Unlink removes the symlink only. For an existing independent prompt, **Back up & link** moves the original to a timestamped sibling before linking. Independent skill folders are never replaced by a link.
- **Settings** controls visible providers, GitHub sync, tag selection and scheduling. Hiding a provider changes the displayed library. Existing links and sync assignments remain in place.
- **Auto**, **Manual**, **Model only** and **Disabled** reflect locally detectable invocation rules. A harness may apply additional runtime policies or require a restart. OpenCode invocation is marked unknown.

Ostrata scans direct user skill folders for Codex, Claude, Agents, OMP, Pi and OpenCode. It reads OMP custom directories, shared Agents skills, Codex invocation policy and disabled entries, and common Claude and Pi frontmatter. It honors CODEX_HOME, CLAUDE_CONFIG_DIR and XDG_CONFIG_HOME. Project-local skills and plugin caches are outside this scope.

## Sync

Use a trusted GitHub repository with an initial commit. Git, GitHub CLI, a signed-in account and a configured Git author are required for bidirectional sync. Pushes go directly to the repository's default branch. Each tag is a directory under the configured path.

```text
skills/
  work/
    review/
      SKILL.md
      scripts/check.sh
  personal/
    travel/
      SKILL.md
```

1. Sign in with `gh auth login --hostname github.com`.
2. In Settings enter an owner/repository and a directory. Leave the directory empty for the repository root. Preview discovers existing tag folders. Create any additional tags here or from a skill's tag dropdown.
3. Choose which tags this machine syncs. No tags are enabled by default. Local skills upload when assigned a selected tag. Downloaded skills default to the Codex directory, optionally linked into Claude. Global prompts stay local.
4. Preview the changes, then use **Sync now**. Optionally enable background sync. The default interval is 720 minutes, twice a day.

A skill with multiple selected tags has a full copy in each tag directory. Deselecting a tag pauses sync for that directory. Removing an assigned tag schedules removal of that synced GitHub copy when the tag is selected. The local skill remains. If the remote copy changed, review it first. Switching repositories or directories resets assignments.

Tags control sync, **not access**. Everyone with repository access can read all tags. The Git cache includes repository history. Review the entire skill directory before uploading, including hidden files and scripts.

### Conflict handling

First sync compares the latest local file modification time against the most recent commit that touched the remote skill. Git does not preserve original file timestamps. Review the preview carefully on a newly copied machine. Equal or unknown times need review.

Subsequent runs compare content hashes against the last successful sync. If both sides changed, Ostrata shows a diff and lets you choose which copy to keep. Background jobs skip conflicts. Divergent changes across multiple remote tag copies need reconciliation in the repository. Missing whole skills are copied back. Changes within a skill replace the whole destination folder, including file deletions. Sync rejects nested links and Git repositories, and never force-pushes.

### Terminal examples

```sh
ostrata list
ostrata create review
ostrata edit review
ostrata edit @prompt Claude
ostrata link @prompt Codex Claude
ostrata link review Codex Pi
ostrata unlink review Pi
ostrata toggle review

ostrata configure OWNER/REPO --directory skills --tags work,personal
ostrata tag review work
ostrata sync --dry-run
ostrata sync
ostrata schedule
ostrata status
ostrata schedule off
```

The tag command toggles an assignment. The editor uses VISUAL or EDITOR, falling back to vi or Notepad. Use a foreground editor. Add `--no-links` to configure to stop automatic Claude links. CLI sync returns exit code 2 for unresolved issues.

### Background jobs

| OS | User scheduler | Notifications |
| --- | --- | --- |
| Linux | systemd timer | notify-send |
| macOS | launchd agent | osascript |
| Windows | Task Scheduler | Windows notification area |

Use `ostrata schedule 60` for hourly sync. Accepted intervals range from 5 to 1440 minutes. Turn it off before moving or uninstalling the executable. No resident Ostrata process is required. Jobs need a usable user session and GitHub credentials. A Linux VPS may need systemd user lingering to run after logout.

Only completed transfers, tag removals and new links trigger notifications. Check `ostrata status` for the latest report or `~/.ostrata/activity.log` for change history on a headless machine. Linux service logs are available through `journalctl --user -u ostrata.service`.

## Development

```sh
cargo fmt --check
cargo test --locked --no-default-features
cargo test --release --locked
cargo clippy --release --all-targets --locked -- -D warnings
```

Unix integration tests run the CLI with temporary home directories, local Git remotes and stand-ins for GitHub authentication, systemd and notification delivery. They do not use your GitHub repository or register real background jobs.
