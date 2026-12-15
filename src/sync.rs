use crate::library::*;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;

pub fn run(cmd: &mut Command) -> Result<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .output()
        .with_context(|| format!("Could not start {}", cmd.get_program().to_string_lossy()))?;
    ensure!(
        out.status.success(),
        "{} {}",
        String::from_utf8_lossy(&out.stderr).trim(),
        String::from_utf8_lossy(&out.stdout).trim()
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}
pub fn auth() -> Result<()> {
    run(Command::new("gh").args(["auth", "status", "--hostname", "github.com", "--active"]))
        .context("Sign in with gh auth login")?;
    Ok(())
}
fn git(path: &Path, args: &[&str]) -> Result<String> {
    run(Command::new("git")
        .current_dir(path)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "credential.helper=",
            "-c",
            "credential.helper=!gh auth git-credential",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args))
}
fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn validate(cfg: &Config) -> Result<()> {
    let (owner, repo) = cfg
        .repo
        .split_once('/')
        .context("Enter a GitHub owner/repository")?;
    valid(owner)?;
    valid(repo)?;
    if !cfg.directory.is_empty() {
        for part in cfg.directory.split('/') {
            valid(part)?
        }
    }
    for t in &cfg.selected {
        valid(t)?
    }
    Ok(())
}
/// Reduce a pasted GitHub link or clone URL to `owner/repository`.
pub fn parse_repo(input: &str) -> Result<String> {
    let mut s = input.trim().trim_matches(|c| c == '<' || c == '>');
    for prefix in ["git+", "https://", "http://", "ssh://", "git://"] {
        s = s.strip_prefix(prefix).unwrap_or(s);
    }
    s = s.strip_prefix("git@").unwrap_or(s);
    s = s.strip_prefix("www.").unwrap_or(s);
    let host = "github.com";
    if s.get(..host.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(host))
        && s[host.len()..].starts_with(['/', ':'])
    {
        s = &s[host.len() + 1..];
    } else {
        ensure!(
            !input.contains("://") && !input.contains('@'),
            "Only github.com links are supported"
        );
        ensure!(
            s.trim_end_matches('/').matches('/').count() == 1,
            "Enter owner/repository or paste a GitHub link"
        );
    }
    let s = s.split(['?', '#']).next().unwrap_or_default();
    let mut parts = s.split('/').filter(|p| !p.is_empty());
    let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
        bail!("Enter owner/repository or paste a GitHub link")
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    valid(owner)?;
    valid(repo)?;
    Ok(format!("{owner}/{repo}"))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Ready {
        private: bool,
        writable: bool,
    },
    /// Exists without a commit, so there is no branch to sync with.
    Empty,
    /// Does not exist, or this account cannot see it.
    Missing,
}
pub fn lookup(repo: &str) -> Result<Remote> {
    let api = |path: String, query: &str| {
        run(Command::new("gh").env("GH_PROMPT_DISABLED", "1").args([
            "api",
            "--hostname",
            "github.com",
            &path,
            "--jq",
            query,
        ]))
    };
    let found = match api(
        format!("repos/{repo}"),
        r#""\(.private) \(.permissions.push)""#,
    ) {
        Ok(found) => found,
        Err(e) if e.to_string().contains("HTTP 404") => return Ok(Remote::Missing),
        Err(e) => return Err(e),
    };
    match api(format!("repos/{repo}/commits?per_page=1"), "length") {
        Err(e) if e.to_string().contains("HTTP 409") => return Ok(Remote::Empty),
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    Ok(Remote::Ready {
        private: found.starts_with("true"),
        writable: found.ends_with("true"),
    })
}
/// Create a missing repository, or give an empty one its first commit.
pub fn prepare(repo: &str) -> Result<()> {
    auth()?;
    match lookup(repo)? {
        Remote::Ready { .. } => {}
        Remote::Missing => {
            run(Command::new("gh")
                .env("GH_PROMPT_DISABLED", "1")
                .args(["repo", "create", repo, "--private", "--add-readme"])
                .args(["--description", "Agent skills synced with Ostrata"]))
            .with_context(|| format!("Could not create {repo}"))?;
        }
        Remote::Empty => {
            run(Command::new("gh")
                .env("GH_PROMPT_DISABLED", "1")
                .args(["api", "--hostname", "github.com", "-X", "PUT"])
                .arg(format!("repos/{repo}/contents/README.md"))
                // "# Agent skills"
                .args(["-f", "message=Initial commit"])
                .args(["-f", "content=IyBBZ2VudCBza2lsbHMK"]))
            .with_context(|| format!("Could not initialize {repo}"))?;
        }
    }
    Ok(())
}
#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Report {
    pub time: String,
    pub actions: Vec<String>,
    pub issues: Vec<String>,
    #[serde(skip)]
    pub conflicts: Vec<Conflict>,
}
#[derive(Clone)]
pub struct Conflict {
    pub name: String,
    pub diff: String,
    pub key: String,
}
impl Report {
    pub fn summary(&self) -> String {
        let mut lines = self.actions.clone();
        lines.extend(self.issues.clone());
        if lines.is_empty() {
            "Up to date".into()
        } else {
            lines.join(" · ")
        }
    }
}
#[derive(Default, Clone, PartialEq, Eq)]
struct Tree {
    files: BTreeMap<String, String>,
    stamp: u64,
}
impl Tree {
    fn id(&self) -> String {
        hash(serde_json::to_vec(&self.files).unwrap())
    }
    fn read(root: &Path, local: bool) -> Result<Self> {
        let mut tree = Self::default();
        if !exists(root) {
            return Ok(tree);
        }
        for e in WalkDir::new(root).follow_root_links(false) {
            let e = e?;
            ensure!(
                !e.file_type().is_symlink() && !e.file_name().eq_ignore_ascii_case(".git"),
                "Refusing nested link or Git directory at {}",
                e.path().display()
            );
            if e.file_type().is_dir() {
                continue;
            }
            ensure!(e.file_type().is_file(), "Unsupported file");
            let mut key = e
                .path()
                .strip_prefix(root)?
                .to_str()
                .context("Expected UTF-8 filenames")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if key == OFF {
                ensure!(local, "Disabled markers cannot be uploaded");
                key = SKILL.into();
            }
            ensure!(
                tree.files.insert(key, hash(fs::read(e.path())?)).is_none(),
                "Duplicate skill file"
            );
            tree.stamp = tree.stamp.max(
                e.metadata()?
                    .modified()?
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            );
        }
        ensure!(
            tree.files.contains_key(SKILL),
            "Expected SKILL.md at {}",
            root.display()
        );
        Ok(tree)
    }
}
fn file(folder: &Path, name: &str) -> PathBuf {
    if name == SKILL && folder.join(OFF).is_file() {
        folder.join(OFF)
    } else {
        folder.join(name)
    }
}
fn replace(src: &Path, dst: &Path, tree: &Tree, old: &Tree, local: bool) -> Result<()> {
    let parent = dst.parent().unwrap();
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".ostrata-")
        .tempdir_in(parent)?;
    let new = stage.path().join("new");
    let backup = stage.path().join("old");
    for name in tree.files.keys() {
        let to = new.join(if local && name == SKILL && dst.join(OFF).is_file() {
            OFF
        } else {
            name
        });
        fs::create_dir_all(to.parent().unwrap())?;
        fs::copy(file(src, name), to)?;
    }
    ensure!(
        Tree::read(&new, local)?.files == tree.files && Tree::read(dst, local)?.files == old.files,
        "Files changed during sync. Retry."
    );
    if dst.exists() {
        fs::rename(dst, &backup)?;
    }
    if let Err(e) = fs::rename(new, dst) {
        if backup.exists() && fs::rename(&backup, dst).is_err() {
            bail!("Restore original files from {}", stage.keep().display())
        }
        return Err(e.into());
    }
    Ok(())
}
fn diff(a: &Path, b: &Path, l: &Tree, r: &Tree, names: [&str; 2]) -> String {
    let mut out = String::new();
    for n in l
        .files
        .keys()
        .chain(r.files.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        if l.files.get(n) == r.files.get(n) {
            continue;
        }
        let left = fs::read_to_string(file(a, n)).unwrap_or_default();
        let right = fs::read_to_string(file(b, n)).unwrap_or_default();
        let text = similar::TextDiff::from_lines(&left, &right)
            .unified_diff()
            .header(&format!("{}/{n}", names[0]), &format!("{}/{n}", names[1]))
            .to_string();
        if text.is_empty() {
            out.push_str(&format!("{n} differs (binary or empty)\n"))
        } else {
            out.push_str(&text)
        }
    }
    out
}
/// Whether two skill folders or prompt files have the same contents.
pub fn identical(a: &Path, b: &Path) -> bool {
    if a.is_dir() && b.is_dir() {
        matches!((Tree::read(a, true), Tree::read(b, true)), (Ok(a), Ok(b)) if a.files == b.files)
    } else {
        matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
    }
}
/// Readable differences between two copies.
pub fn compare(a: &Path, b: &Path) -> Result<String> {
    if a.is_dir() && b.is_dir() {
        return Ok(diff(
            a,
            b,
            &Tree::read(a, true)?,
            &Tree::read(b, true)?,
            ["shown", "other"],
        ));
    }
    Ok(
        similar::TextDiff::from_lines(&fs::read_to_string(a)?, &fs::read_to_string(b)?)
            .unified_diff()
            .header("shown", "other")
            .to_string(),
    )
}
fn checked(root: &Path, part: &str) -> Result<PathBuf> {
    let mut p = root.to_owned();
    for s in part.split('/').filter(|s| !s.is_empty()) {
        valid(s)?;
        p.push(s);
        ensure!(!p.is_symlink(), "Refusing symlink {}", p.display());
    }
    Ok(p)
}
fn checkout(lib: &Library, url: &str, tmp: &Path) -> Result<String> {
    let cache = lib.data.join("git").join(hash(url));
    if !cache.exists() {
        fs::create_dir_all(&cache)?;
        git(&cache, &["init", "--bare"])?;
    }
    let refs = git(&cache, &["ls-remote", "--symref", url, "HEAD"])?;
    let branch = refs
        .lines()
        .find_map(|s| s.strip_prefix("ref: refs/heads/"))
        .and_then(|s| s.split_whitespace().next())
        .context("Initialize the GitHub repository with a commit first")?;
    let oid = refs
        .lines()
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    if git(
        &cache,
        &[
            "for-each-ref",
            "--format=%(objectname)",
            "refs/heads/snapshot",
        ],
    )? != oid
    {
        git(
            &cache,
            &[
                "fetch",
                "-q",
                "--no-tags",
                url,
                &format!("+refs/heads/{branch}:refs/heads/snapshot"),
            ],
        )?;
    }
    git(
        tmp,
        &[
            "clone",
            "-q",
            "--no-checkout",
            "-b",
            "snapshot",
            cache.to_str().context("Invalid cache path")?,
            ".",
        ],
    )?;
    if !lib.config.directory.is_empty() {
        git(
            tmp,
            &[
                "sparse-checkout",
                "set",
                "--no-cone",
                &format!("/{}/", lib.config.directory),
            ],
        )?;
    }
    git(tmp, &["checkout", "-q", "snapshot"])?;
    Ok(branch.to_string())
}
pub fn sync(
    lib: &mut Library,
    preview: bool,
    choice: Option<(String, bool)>,
    background: bool,
) -> Result<Report> {
    let _lock = lib.lock()?;
    validate(&lib.config)?;
    let mut report = Report {
        time: chrono::Local::now().format("%b %d, %H:%M").to_string(),
        ..Default::default()
    };
    let url = format!("https://github.com/{}.git", lib.config.repo);
    let result = auth().and_then(|_| exchange(lib, &url, preview, choice, &mut report));
    if let Err(e) = &result {
        report.issues.push(format!("{e:#}"));
    }
    if !preview {
        if background && !report.actions.is_empty() {
            crate::schedule::notify(&report.actions.join(", "));
        }
        write_json(&lib.data.join("last.json"), &report)?;
        if !report.actions.is_empty() {
            let mut log = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(lib.data.join("activity.log"))?;
            writeln!(log, "{}", serde_json::to_string(&report)?)?;
        }
    }
    result?;
    Ok(report)
}
type Index = BTreeMap<String, String>;
struct Pull {
    src: PathBuf,
    dst: PathBuf,
    old: Tree,
    new: Tree,
    name: String,
}
fn exchange(
    lib: &mut Library,
    url: &str,
    preview: bool,
    choice: Option<(String, bool)>,
    report: &mut Report,
) -> Result<()> {
    let work = tempfile::tempdir()?;
    let tmp = work.path();
    let branch = checkout(lib, url, tmp)?;
    let root = checked(tmp, &lib.config.directory)?;
    let baseline = lib.data.join(format!(
        "base-{}.json",
        hash(format!("{url}/{branch}/{}", lib.config.directory))
    ));
    let mut base: Index = json(&baseline)?;
    let mut cfg = lib.config.clone();
    let mut targets: BTreeMap<String, Names> = BTreeMap::new();
    if root.is_dir() {
        for dir in fs::read_dir(&root)?.flatten() {
            let t = dir.file_name().to_string_lossy().to_string();
            if valid(&t).is_err() || !dir.file_type()?.is_dir() {
                continue;
            }
            for e in fs::read_dir(dir.path())?.flatten() {
                if !e.file_type()?.is_dir() || !e.path().join(SKILL).is_file() {
                    continue;
                }
                cfg.tags.insert(t.clone());
                if !cfg.selected.contains(&t) {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                valid(&name)?;
                let key = format!("{t}/{name}");
                // Only an explicit untag action may remove a remote directory.
                if !cfg.removed.contains(&key) {
                    cfg.assigned
                        .entry(name.clone())
                        .or_default()
                        .insert(t.clone());
                }
                targets.entry(name).or_default().insert(t.clone());
            }
        }
    }
    // A selected tag is a full replica. Unselected tags are never staged.
    for (name, tags) in &cfg.assigned {
        valid(name)?;
        for t in tags.intersection(&cfg.selected) {
            targets.entry(name.clone()).or_default().insert(t.clone());
        }
    }
    let mut pulls = vec![];
    let mut uploads = vec![];
    let mut links = vec![];
    for (name, tags) in targets {
        let fallback = lib.skill(lib.main(), &name);
        let dst = cfg.sources.get(&name).cloned().unwrap_or(fallback);
        let local = Tree::read(&dst, true)?;
        let mut remote = vec![];
        let mut removed = vec![];
        for t in tags {
            let key = format!("{t}/{name}");
            let src = checked(&root, &key)?;
            let r = Tree::read(&src, false)?;
            if cfg.removed.contains(&key) {
                if base.get(&key) == Some(&r.id()) {
                    removed.push((key, src));
                } else {
                    report
                        .issues
                        .push(format!("{key} changed before untagging. Review it first."));
                }
                continue;
            }
            remote.push((key, src, r));
        }
        if !remote.is_empty() {
            // At most one distinct changed remote version can win without a choice.
            let changed: Vec<_> = remote
                .iter()
                .filter(|(k, _, r)| !r.files.is_empty() && base.get(k) != Some(&r.id()))
                .collect();
            if changed
                .iter()
                .any(|(_, _, r)| r.files != changed[0].2.files)
            {
                report.issues.push(format!(
                    "Divergent tag copies of {name}. Reconcile them in GitHub."
                ));
                continue;
            }
            let candidate = changed
                .first()
                .copied()
                .or_else(|| remote.iter().find(|(_, _, r)| !r.files.is_empty()));
            let mut pull = false;
            if let Some((key, path, r)) = candidate {
                if local.files.is_empty() {
                    pull = true
                } else if local.files != r.files {
                    let mut conflict = false;
                    if let Some(old) = base.get(key) {
                        pull = old == &local.id();
                        conflict = !pull && old != &r.id();
                    } else {
                        let stamp = git(
                            tmp,
                            &[
                                "log",
                                "-1",
                                "--format=%ct",
                                "--",
                                path.strip_prefix(tmp)?.to_str().unwrap(),
                            ],
                        )?
                        .parse::<u64>()
                        .unwrap_or(0);
                        if stamp == 0 || local.stamp == stamp {
                            conflict = true
                        } else {
                            pull = stamp > local.stamp
                        }
                    }
                    if conflict {
                        let token = hash(format!("{url}/{key}/{}/{}", local.id(), r.id()));
                        if let Some((_, keep_local)) = choice.as_ref().filter(|(k, _)| *k == token)
                        {
                            pull = !*keep_local;
                        } else {
                            report.issues.push(format!("Conflict: {name}"));
                            report.conflicts.push(Conflict {
                                name: name.clone(),
                                diff: diff(&dst, path, &local, r, ["local", "github"]),
                                key: token,
                            });
                            continue;
                        }
                    }
                }
            } else if local.files.is_empty() {
                continue;
            }
            let (src, final_tree) = if pull {
                let (_, path, r) = candidate.unwrap();
                pulls.push(Pull {
                    src: path.clone(),
                    dst: dst.clone(),
                    new: r.clone(),
                    old: local.clone(),
                    name: name.clone(),
                });
                (path, r)
            } else {
                (&dst, &local)
            };
            for (key, path, r) in &remote {
                if r.files != final_tree.files {
                    replace(src, path, final_tree, r, false)?;
                    let rel = path.strip_prefix(tmp)?.to_str().unwrap();
                    git(tmp, &["add", "-A", "--", rel])?;
                    let tracked = git(tmp, &["ls-files", "-z", "--", rel])?;
                    ensure!(
                        tracked.split_terminator('\0').count() == final_tree.files.len(),
                        "Git ignored files in {name}. Check your ignore rules."
                    );
                    uploads.push(format!("↑ {key}"));
                }
                base.insert(key.clone(), final_tree.id());
            }
            cfg.sources.insert(name.clone(), dst.clone());
            let peer = lib.peer();
            let dest = lib.skill(peer, &name);
            if cfg.links && lib.shown(peer) && !exists(&dest) && dest != dst {
                links.push((name.clone(), dst, dest));
            }
        }
        for (key, path) in removed {
            git(
                tmp,
                &["rm", "-qr", "--", path.strip_prefix(tmp)?.to_str().unwrap()],
            )?;
            base.remove(&key);
            cfg.removed.remove(&key);
            uploads.push(format!("Untag {key}"));
        }
    }
    if cfg.selected.is_empty() {
        report
            .issues
            .push("Select tags in Settings to start syncing".into());
    }
    if !uploads.is_empty() {
        if !preview {
            git(tmp, &["commit", "-qm", "Sync skill tags"])?;
            git(
                tmp,
                &["push", "-q", url, &format!("HEAD:refs/heads/{branch}")],
            )?;
        }
        report.actions.extend(uploads);
    }
    for p in pulls {
        if !preview {
            replace(&p.src, &p.dst, &p.new, &p.old, true)?;
        }
        report.actions.push(format!("↓ {}", p.name));
    }
    for (name, src, dst) in links {
        if !preview && let Err(e) = link(&src, &dst) {
            report.issues.push(format!("Link {name}: {e}"));
            continue;
        }
        report.actions.push(format!("Linked {name}"));
    }
    if preview {
        lib.config.tags = cfg.tags;
    } else {
        lib.config = cfg;
        lib.persist()?;
        write_json(&baseline, &base)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_links_become_repositories() {
        for s in [
            "me/skills",
            " me/skills/ ",
            "https://github.com/me/skills",
            "http://www.github.com/me/skills.git",
            "github.com/me/skills/tree/main/a?tab=readme#top",
            "git@github.com:me/skills.git",
            "ssh://git@github.com/me/skills.git",
            "https://GitHub.com/me/skills/",
        ] {
            assert_eq!(parse_repo(s).unwrap(), "me/skills", "{s}");
        }
        for s in [
            "",
            "me",
            "me/",
            "a/b/c",
            "https://github.com/me",
            "https://gitlab.com/me/skills",
            "https://github.com.evil.org/me/skills",
        ] {
            assert!(parse_repo(s).is_err(), "{s}");
        }
    }
}
