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

- **Skills** lets you search, enable or disable skills and see which agents use them.
- **Prompts** lets you edit each agent’s global instructions.
- **Link to** shares a skill or prompt across agents. Edits apply everywhere it’s linked. Unlinking keeps the original.

For terminal use, try `ostrata list`, `ostrata edit review` or `ostrata --help`.

## Sync across computers

1. Install Git and the GitHub CLI, configure your Git author and run `gh auth login`.
2. In **Settings**, choose a trusted GitHub repository with at least one commit. Select the tags this computer should sync.
3. Assign tags to skills, preview changes and select **Sync now**. Enable scheduled sync if you want it to run automatically.

Sync writes entire skill folders to the repository’s default branch. Everyone with repository access can read every tag. Global prompts stay local. Background sync skips conflicts so you can review them.

## Updates

Release builds automatically install stable updates in the background. Restart Ostrata to use the new version. Run `ostrata update` to check now or set `OSTRATA_NO_UPDATE=1` to disable automatic checks. Updates require curl and write access to the install folder.
