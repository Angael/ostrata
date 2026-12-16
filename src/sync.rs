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
/// Folder inside the repository. Blank means the default and `/` means the top level.
pub fn parse_directory(input: &str) -> String {
    match input.trim() {
        "" => "skills".into(),
        "." => String::new(),
        s => s.trim_matches('/').into(),
    }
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
    #[serde(skip)]
    pub onboarding: Option<String>,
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
        if let Some(info) = &self.onboarding {
            lines.insert(0, info.clone());
        }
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
    choice: Option<(Names, bool)>,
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
/// Lists every synced skill next to the skill folders in the repository.
pub const MANIFEST: &str = "ostrata.json";
const VERSION: u32 = 1;
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    #[serde(default)]
    skills: BTreeMap<String, Entry>,
}
impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: VERSION,
            skills: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    tags: Names,
}
impl Manifest {
    fn read(path: &Path) -> Result<Self> {
        ensure!(!path.is_symlink(), "Refusing symlink {}", path.display());
        let found: Self = json(path)?;
        ensure!(
            found.version == VERSION,
            "{MANIFEST} uses format {}. Update Ostrata to sync this repository.",
            found.version
        );
        for (name, entry) in &found.skills {
            valid(name)?;
            entry.tags.iter().try_for_each(|t| valid(t))?;
        }
        Ok(found)
    }
}
/// What this computer and the repository last agreed on for one skill.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Base {
    /// Contents at the last sync. Empty if the skill was never synced here.
    id: String,
    tags: Names,
}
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
    choice: Option<(Names, bool)>,
    report: &mut Report,
) -> Result<()> {
    let work = tempfile::tempdir()?;
    let tmp = work.path();
    let branch = checkout(lib, url, tmp)?;
    let root = checked(tmp, &lib.config.directory)?;
    let baseline = lib.data.join(format!(
        "sync-{}.json",
        hash(format!("{url}/{branch}/{}", lib.config.directory))
    ));
    let mut base: BTreeMap<String, Base> = json(&baseline)?;
    let mut cfg = lib.config.clone();
    let mut manifest = Manifest::read(&root.join(MANIFEST))?;
    let published = manifest.clone();
    let removals: Vec<(String, String)> = cfg
        .removed
        .iter()
        .filter_map(|k| k.split_once('/'))
        .map(|(t, n)| (n.to_owned(), t.to_owned()))
        .collect();
    let mut names: Names = published.skills.keys().cloned().collect();
    names.extend(cfg.assigned.keys().cloned());
    names.extend(removals.iter().map(|(n, _)| n.clone()));
    cfg.tags
        .extend(published.skills.values().flat_map(|e| e.tags.clone()));

    let mut pulls = vec![];
    let mut uploads = vec![];
    let mut links = vec![];
    let targets = lib.link_targets();
    let first = base.values().all(|entry| entry.id.is_empty());
    let mut existing = BTreeMap::<String, Vec<PathBuf>>::new();
    if first || names.iter().any(|name| !cfg.sources.contains_key(name)) {
        for item in lib.items()?.into_iter().filter(|i| !i.prompt) {
            existing
                .entry(item.name.clone())
                .or_default()
                .push(item.folder().into());
        }
    }
    let mut identical = 0;
    for name in names {
        valid(&name)?;
        let listed = published.skills.get(&name);
        let theirs = listed.map(|e| e.tags.clone()).unwrap_or_default();
        let last = base.get(&name).cloned().unwrap_or_default();
        // A tag that disappeared from GitHub was removed on another computer.
        let mut tags: Names = cfg
            .assigned
            .get(&name)
            .into_iter()
            .flatten()
            .filter(|t| theirs.contains(*t) || !last.tags.contains(*t))
            .chain(&theirs)
            .cloned()
            .collect();
        // Only an explicit untag on this computer removes a tag from GitHub.
        for (_, t) in removals.iter().filter(|(n, _)| *n == name) {
            tags.remove(t);
            cfg.removed.remove(&format!("{t}/{name}"));
        }
        let path = checked(&root, &name)?;
        let rel = path.strip_prefix(tmp)?.to_str().unwrap().to_owned();
        if tags.is_empty() && !theirs.is_empty() {
            let remote = Tree::read(&path, false)?;
            if remote.files.is_empty() || remote.id() == last.id {
                if !remote.files.is_empty() {
                    git(tmp, &["rm", "-qr", "--", &rel])?;
                }
                manifest.skills.remove(&name);
                uploads.push(format!("Removed {name} from GitHub"));
            } else {
                report.issues.push(format!(
                    "{name} changed on GitHub since the last sync, so its tags were kept. Review it, then untag again."
                ));
                tags = theirs.clone();
            }
        }
        if tags.is_empty() {
            cfg.assigned.remove(&name);
            base.remove(&name);
            continue;
        }
        let mut agreed = None;
        // Skills without a selected tag never leave or reach this computer.
        if !tags.is_disjoint(&cfg.selected) {
            let fallback = lib.skill(lib.main(), &name);
            let dst = if let Some(source) = cfg.sources.get(&name) {
                source.clone()
            } else {
                match existing.get(&name).map(Vec::as_slice).unwrap_or_default() {
                    [] => fallback,
                    [path]
                        if PROVIDERS.iter().any(|p| {
                            let candidate = lib.skill(p, &name);
                            !candidate.is_symlink()
                                && candidate.canonicalize().is_ok_and(|real| real == *path)
                        }) =>
                    {
                        path.clone()
                    }
                    _ => {
                        report.issues.push(format!(
                            "{name}: merge separate copies or tag the intended local folder first"
                        ));
                        continue;
                    }
                }
            };
            let local = Tree::read(&dst, true)?;
            let remote = Tree::read(&path, false)?;
            if local.files.is_empty() && remote.files.is_empty() {
                continue;
            }
            if local.files == remote.files {
                identical += 1;
            }
            let mut pull = false;
            if local.files.is_empty() {
                pull = true
            } else if !remote.files.is_empty() && local.files != remote.files {
                pull = last.id == local.id();
                let conflict = !pull && last.id != remote.id();
                if conflict {
                    let token = hash(serde_json::to_vec(&(
                        url,
                        &branch,
                        &cfg.directory,
                        &name,
                        &dst,
                        local.id(),
                        remote.id(),
                    ))?);
                    if let Some((_, keep_local)) =
                        choice.as_ref().filter(|(k, _)| k.contains(&token))
                    {
                        pull = !*keep_local;
                    } else {
                        report.issues.push(format!("Conflict: {name}"));
                        report.conflicts.push(Conflict {
                            name: name.clone(),
                            diff: diff(&dst, &path, &local, &remote, ["local", "github"]),
                            key: token,
                        });
                        // An untag waits until the conflict is settled.
                        for (_, t) in removals.iter().filter(|(n, _)| *n == name) {
                            cfg.removed.insert(format!("{t}/{name}"));
                        }
                        continue;
                    }
                }
            }
            if pull {
                agreed = Some(remote.id());
                pulls.push(Pull {
                    src: path,
                    dst: dst.clone(),
                    new: remote,
                    old: local,
                    name: name.clone(),
                });
            } else {
                agreed = Some(local.id());
                if local.files != remote.files {
                    replace(&dst, &path, &local, &remote, false)?;
                    git(tmp, &["add", "-A", "--", &rel])?;
                    let tracked = git(tmp, &["ls-files", "-z", "--", &rel])?;
                    ensure!(
                        tracked.split_terminator('\0').count() == local.files.len(),
                        "Git ignored files in {name}. Check your ignore rules."
                    );
                    uploads.push(format!("↑ {name}"));
                }
            }
            cfg.sources.insert(name.clone(), dst.clone());
            for provider in PROVIDERS {
                if !lib.shown(provider) || !targets.contains(provider) {
                    continue;
                }
                let dest = lib.skill(provider, &name);
                if !exists(&dest) && dest != dst {
                    links.push((format!("{name} → {provider}"), dst.clone(), dest));
                }
            }
        }
        if listed.is_none() && agreed.is_none() {
            continue;
        }
        if tags != theirs {
            manifest
                .skills
                .insert(name.clone(), Entry { tags: tags.clone() });
            if !uploads.contains(&format!("↑ {name}")) {
                uploads.push(format!("Tagged {name}"));
            }
        }
        // Remote-only skills stay out of the local settings.
        if agreed.is_some() || cfg.assigned.contains_key(&name) {
            cfg.assigned.insert(name.clone(), tags.clone());
            base.insert(
                name,
                Base {
                    id: agreed.unwrap_or(last.id),
                    tags,
                },
            );
        }
    }
    if preview && first && !published.skills.is_empty() {
        let local_only = existing
            .keys()
            .filter(|n| !published.skills.contains_key(*n) && !cfg.assigned.contains_key(*n))
            .count();
        report.onboarding = Some(format!(
            "{} on GitHub · {identical} identical · {} downloads · {} conflicts · {local_only} local only",
            published.skills.len(),
            pulls.len(),
            report.conflicts.len()
        ));
    }
    if cfg.selected.is_empty() {
        report
            .issues
            .push("Select tags in Settings to start syncing".into());
    }
    if manifest != published {
        let path = root.join(MANIFEST);
        write_json(&path, &manifest)?;
        git(
            tmp,
            &["add", "--", path.strip_prefix(tmp)?.to_str().unwrap()],
        )?;
    }
    if !uploads.is_empty() {
        if !preview {
            git(tmp, &["commit", "-qm", "Sync skills"])?;
            git(
                tmp,
                &["push", "-q", url, &format!("HEAD:refs/heads/{branch}")],
            )?;
        }
        report.actions.extend(uploads);
    }
    for p in pulls {
        if !preview {
            if !p.old.files.is_empty() {
                let backups = lib.data.join("backups");
                fs::create_dir_all(&backups)?;
                let backup = tempfile::Builder::new()
                    .prefix("sync-")
                    .tempdir_in(backups)?;
                let folder = backup.path().join(&p.name);
                for name in p.old.files.keys() {
                    let source = file(&p.dst, name);
                    let dest = folder.join(source.strip_prefix(&p.dst)?);
                    fs::create_dir_all(dest.parent().unwrap())?;
                    fs::copy(source, dest)?;
                }
                ensure!(
                    Tree::read(&folder, true)? == p.old,
                    "Backup verification failed"
                );
                let _ = backup.keep();
            }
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
