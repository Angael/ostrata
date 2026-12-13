mod library;
mod schedule;
mod sync;
#[cfg(feature = "desktop")]
mod ui;
mod update;
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use library::*;
use std::io::IsTerminal;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    #[command(subcommand)]
    command: Option<Cmd>,
}
#[derive(Subcommand)]
enum Cmd {
    Ui,
    /// Install the latest stable GitHub release.
    Update {
        #[arg(long, hide = true)]
        background: bool,
    },
    List,
    Status,
    Create {
        name: String,
        #[arg(default_value = "Codex")]
        provider: String,
    },
    /// Open a skill or @prompt in your terminal editor.
    Edit {
        name: String,
        #[arg(default_value = "Codex")]
        provider: String,
    },
    Toggle {
        name: String,
        #[arg(default_value = "Codex")]
        provider: String,
    },
    /// Link a skill or @prompt from one provider to another.
    Link {
        name: String,
        from: String,
        to: String,
        #[arg(long)]
        backup: bool,
    },
    Unlink {
        name: String,
        provider: String,
    },
    /// Toggle a tag assignment for one skill.
    Tag {
        name: String,
        tag: String,
        #[arg(default_value = "Codex")]
        provider: String,
    },
    /// Choose an owner/repository and comma-separated tags to sync.
    Configure {
        repo: String,
        #[arg(long, default_value = "skills")]
        directory: String,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        #[arg(long)]
        no_links: bool,
    },
    Sync {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, hide = true)]
        background: bool,
    },
    /// Install or update the timer in minutes, or remove with off.
    Schedule {
        #[arg(default_value = "720")]
        minutes: String,
    },
}
fn main() -> Result<()> {
    let command = Args::parse().command.unwrap_or(Cmd::Ui);
    if let Cmd::Update { background } = command {
        return update::run(background);
    }
    update::start(matches!(command, Cmd::Ui));
    let mut lib = Library::open()?;
    match command {
        Cmd::Update { .. } => unreachable!(),
        Cmd::Ui => {
            #[cfg(feature = "desktop")]
            ui::launch(lib);
            #[cfg(not(feature = "desktop"))]
            anyhow::bail!("CLI-only build. Run ostrata --help");
        }
        Cmd::List => {
            for i in lib.items()? {
                use std::io::Write;
                writeln!(
                    std::io::stdout(),
                    "{}\t{}\t{}\t{}\t{}",
                    i.name,
                    i.routes
                        .iter()
                        .map(|r| format!(
                            "{}{} {}",
                            r.provider,
                            if r.linked { " ↗" } else { "" },
                            r.mode
                        ))
                        .collect::<Vec<_>>()
                        .join(", "),
                    lib.tags(&i).into_iter().collect::<Vec<_>>().join(", "),
                    i.path.display(),
                    i.description
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                )?;
            }
        }
        Cmd::Status => {
            println!("{}", serde_json::to_string_pretty(&lib.config)?);
            let report: sync::Report = json(&lib.data.join("last.json"))?;
            if !report.time.is_empty() {
                println!("{} · {}", report.time, report.summary());
            }
        }
        Cmd::Create { name, provider } => {
            let _l = lib.lock()?;
            ensure!(lib.roots.contains_key(&provider), "Unknown provider");
            println!("{}", lib.create(&name, &provider)?.display())
        }
        Cmd::Toggle { name, provider } => {
            let _l = lib.lock()?;
            lib.find(&name, &provider)?.toggle()?;
        }
        Cmd::Edit { name, provider } => {
            let item = lib.find(&name, &provider)?;
            let old = item.text()?;
            let scratch = tempfile::Builder::new().suffix(".md").tempfile()?;
            std::fs::write(scratch.path(), &old)?;
            let editor = std::env::var("VISUAL")
                .or_else(|_| std::env::var("EDITOR"))
                .unwrap_or_else(|_| {
                    if cfg!(windows) {
                        "notepad.exe".into()
                    } else {
                        "vi".into()
                    }
                });
            let mut args = editor.split_whitespace();
            ensure!(
                std::process::Command::new(args.next().unwrap_or("vi"))
                    .args(args)
                    .arg(scratch.path())
                    .status()?
                    .success(),
                "Editor failed"
            );
            let updated = std::fs::read_to_string(scratch.path())?;
            let _l = lib.lock()?;
            if let Err(e) = item.save(&old, &updated) {
                anyhow::bail!("{e}. Draft retained at {}", scratch.keep()?.1.display())
            }
        }
        Cmd::Link {
            name,
            from,
            to,
            backup,
        } => {
            let _l = lib.lock()?;
            let item = lib.find(&name, &from)?;
            ensure!(lib.roots.contains_key(&to), "Unknown provider");
            let dest = if item.prompt {
                lib.prompt(&to)
            } else {
                lib.skill(&to, &item.name)
            };
            if backup && item.prompt && exists(&dest) {
                println!("Saved {}", lib.backup_prompt(&item, &to)?.display());
                return Ok(());
            }
            ensure!(!exists(&dest), "Destination already exists");
            lib.route(&item, &to)?;
        }
        Cmd::Unlink { name, provider } => {
            let _l = lib.lock()?;
            ensure!(lib.roots.contains_key(&provider), "Unknown provider");
            let dest = if name == "@prompt" {
                lib.prompt(&provider)
            } else {
                valid(&name)?;
                lib.skill(&provider, &name)
            };
            unlink(&dest)?;
        }
        Cmd::Tag {
            name,
            tag,
            provider,
        } => {
            let _l = lib.lock()?;
            lib.assign(&lib.find(&name, &provider)?, &tag)?;
        }
        Cmd::Configure {
            repo,
            directory,
            tags,
            no_links,
        } => {
            let _l = lib.lock()?;
            configure(&mut lib, repo, directory)?;
            lib.config.selected = tags.into_iter().collect();
            lib.config.tags.extend(lib.config.selected.clone());
            lib.config.links = !no_links;
            sync::validate(&lib.config)?;
            lib.persist()?;
        }
        Cmd::Sync {
            dry_run,
            background,
        } => {
            let mut report = sync::sync(&mut lib, dry_run, None, background)?;
            println!("{}", report.summary());
            for c in report.conflicts.clone() {
                if background {
                    break;
                }
                println!("{}\n{}", c.name, c.diff);
                if !dry_run && std::io::stdin().is_terminal() {
                    println!("Keep [l]ocal, [g]ithub or [s]kip?");
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line)?;
                    if matches!(line.trim(), "l" | "g") {
                        report =
                            sync::sync(&mut lib, false, Some((c.key, line.trim() == "l")), false)?;
                    }
                }
            }
            if !report.issues.is_empty() {
                std::process::exit(2)
            }
        }
        Cmd::Schedule { minutes } => schedule::set(
            &mut lib,
            if minutes == "off" {
                None
            } else {
                Some(minutes.parse()?)
            },
        )?,
    }
    Ok(())
}
fn configure(lib: &mut Library, repo: String, directory: String) -> Result<()> {
    if lib.config.repo != repo || lib.config.directory != directory {
        if !lib.config.repo.is_empty() {
            lib.config.removed.clear();
            lib.config.assigned.clear();
            lib.config.sources.clear();
            lib.config.selected.clear();
        }
        lib.config.repo = repo;
        lib.config.directory = directory;
    }
    sync::validate(&lib.config)
}
