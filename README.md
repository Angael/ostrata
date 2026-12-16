# Ostrata

Manage coding agent skills and global prompts from one desktop app or the command line. Ostrata finds skills for Codex, Claude, Agents, OMP, Pi and OpenCode.

## Install

Download the **desktop** or **CLI** binary for your system from [GitHub Releases](https://github.com/Angael/ostrata/releases) when available. Rename it to `ostrata` (`ostrata.exe` on Windows) and put it in a writable folder on your PATH. On Linux and macOS, run `chmod +x ostrata` first.

To build from source, install Git, Rust via rustup and a C/C++ toolchain. Linux desktop builds also need the [Linux development packages](.github/workflows/release.yml) listed in the release workflow.

```sh
git clone https://github.com/Angael/ostrata.git
cd ostrata
./install.sh
```

Use `./install.sh --cli` for a terminal-only install. On Windows, run `cargo install --locked --path .` instead of the install script.

## Get started

Run `ostrata ui` to open the desktop app.

- **Skills** lets you search, enable or disable skills and spot the ones an agent is missing.
- Click a skill’s title to rename it. Its folder, links and tags follow.
- **Prompts** lets you edit each agent’s global instructions.
- Click an agent’s chip to turn a skill on or off there. One agent holds the real files and the others link to them, so you edit in one place.
- **Keep this one** merges separate copies into a single main copy with links. Replaced copies are saved in `~/.ostrata/backups`.
- **Main harness** in Settings picks where real files go. The default is Codex.

For terminal use, try `ostrata list`, `ostrata edit review`, `ostrata merge review`, `ostrata rename review code-review` or `ostrata --help`.

## Sync across computers

1. Install Git and the GitHub CLI, configure your Git author and run `gh auth login`.
2. In **Settings**, type a GitHub repository or paste its link. Ostrata checks that it exists and can create a private one for you. Skills go into its `skills` folder unless you choose another. Select the tags this computer should sync.
3. Save the repository to discover its tags. Choose tags and agents to auto-link, review the preview and select **Connect**. For a new empty repository, tag local skills and select **Sync now**.
4. Matching skills are reused. If versions differ on first sync, review each change or choose **Prefer GitHub** or **Prefer local** for all listed conflicts. Ostrata saves replaced local folders in `~/.ostrata/backups`. Enable scheduled sync for future changes.

Sync writes to the repository’s default branch. Each skill is stored once as `skills/<name>`, and `skills/ostrata.json` lists its tags. Removing a skill’s last tag takes it off GitHub and leaves local files alone. Other computers keep their local copy, also after a rename. Everyone with repository access can read every tag. Global prompts stay local. Background sync skips conflicts so you can review them.

## Updates

Release builds automatically install stable updates in the background. Restart Ostrata to use the new version. Run `ostrata update` to check now or set `OSTRATA_NO_UPDATE=1` to disable automatic checks. Updates require curl and write access to the install folder.
