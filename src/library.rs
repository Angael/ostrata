use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

pub const PROVIDERS: [&str; 6] = ["Codex", "Claude", "Agents", "OMP", "Pi", "OpenCode"];
pub const SKILL: &str = "SKILL.md";
pub const OFF: &str = "SKILL.md.ostrata-disabled";
pub type Names = BTreeSet<String>;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub repo: String,
    pub directory: String,
    pub ignored: Names,
    pub tags: Names,
    pub selected: Names,
    pub removed: Names,
    pub assigned: BTreeMap<String, Names>,
    pub sources: BTreeMap<String, PathBuf>,
    /// Harness whose folder holds the real files. The others link to it.
    pub primary: String,
    pub links: bool,
    pub link_targets: Option<Names>,
    pub interval: u32,
    pub scheduled: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            repo: String::new(),
            directory: "skills".into(),
            ignored: Names::new(),
            tags: Names::new(),
            selected: Names::new(),
            removed: Names::new(),
            assigned: Default::default(),
            sources: Default::default(),
            primary: "Codex".into(),
            links: true,
            link_targets: None,
            interval: 720,
            scheduled: false,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Library {
    pub data: PathBuf,
    pub roots: BTreeMap<String, PathBuf>,
    pub config: Config,
    saved: std::cell::RefCell<Config>,
}
#[derive(Clone, Debug)]
pub struct Route {
    pub provider: String,
    pub path: PathBuf,
    pub linked: bool,
    pub mode: String,
}
/// How one harness sees a skill or prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Holds the real files.
    Main,
    Linked,
    /// Read through another harness's folder or a custom directory.
    Inherited,
    /// Has its own, separate file or folder with this name.
    Separate,
    /// Holds a link whose target is gone.
    Broken,
    Absent,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub routes: Vec<Route>,
    pub prompt: bool,
    pub description: String,
}
impl Item {
    pub fn off(&self) -> bool {
        self.path.ends_with(OFF)
    }
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap()
    }
    /// The real file (prompts) or folder (skills) that links point to.
    pub fn source(&self) -> &Path {
        if self.prompt {
            &self.path
        } else {
            self.folder()
        }
    }
    pub fn text(&self) -> Result<String> {
        match fs::read_to_string(&self.path) {
            Err(e) if self.prompt && e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            other => Ok(other?),
        }
    }
    pub fn save(&self, old: &str, new: &str) -> Result<()> {
        ensure!(
            self.text()? == old,
            "File changed on disk. Reload before saving."
        );
        ensure!(
            !self.path.is_symlink(),
            "File has been relinked. Reload before saving."
        );
        atomic(&self.path, new.as_bytes())
    }
    pub fn toggle(&self) -> Result<()> {
        ensure!(!self.prompt, "Only skills can be disabled");
        ensure!(
            self.path.ends_with(SKILL) || self.off(),
            "This skill links to a custom file. Toggle its provider link instead."
        );
        let dest = self
            .path
            .with_file_name(if self.off() { SKILL } else { OFF });
        ensure!(
            !exists(&dest),
            "Another file already exists at {}",
            dest.display()
        );
        fs::rename(&self.path, dest)?;
        Ok(())
    }
}
pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}
/// Every separate copy of a skill, or every existing global prompt.
pub fn copies(items: &[Item], item: &Item) -> Vec<usize> {
    (0..items.len())
        .filter(|n| {
            let i = &items[*n];
            i.prompt == item.prompt
                && if i.prompt {
                    i.path.exists()
                } else {
                    i.name == item.name
                }
        })
        .collect()
}
pub fn valid(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 80
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !name.ends_with('.'),
        "Use letters, numbers, hyphens, underscores or dots. Start with a letter or number."
    );
    Ok(())
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("Missing parent")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    if let Ok(meta) = path.metadata() {
        tmp.as_file().set_permissions(meta.permissions())?;
    }
    tmp.persist(path)?;
    Ok(())
}
pub fn json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)
            .with_context(|| format!("Invalid {}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec_pretty(value)?)
}
pub fn link(source: &Path, dest: &Path) -> Result<()> {
    ensure!(source.exists(), "Create the source first");
    ensure!(
        !exists(dest),
        "{} already exists. Existing files are never replaced.",
        dest.display()
    );
    fs::create_dir_all(dest.parent().unwrap())?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, dest)?;
    #[cfg(windows)]
    if source.is_dir() {
        std::os::windows::fs::symlink_dir(source, dest)?
    } else {
        std::os::windows::fs::symlink_file(source, dest)?
    }
    Ok(())
}
pub fn unlink(path: &Path) -> Result<()> {
    ensure!(path.is_symlink(), "Only symlinks can be removed");
    #[cfg(windows)]
    if path.is_dir() {
        fs::remove_dir(path)?;
        return Ok(());
    }
    fs::remove_file(path)?;
    Ok(())
}
/// Move a file or folder, also across filesystems.
fn relocate(src: &Path, dst: &Path) -> Result<()> {
    ensure!(!exists(dst), "{} already exists", dst.display());
    fs::create_dir_all(dst.parent().context("Missing parent")?)?;
    match fs::rename(src, dst) {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        other => return Ok(other?),
    }
    let copy = || -> Result<()> {
        for e in walkdir::WalkDir::new(src) {
            let e = e?;
            let to = match e.path().strip_prefix(src)? {
                rel if rel.as_os_str().is_empty() => dst.to_owned(),
                rel => dst.join(rel),
            };
            if e.file_type().is_dir() {
                fs::create_dir(&to)?;
            } else {
                ensure!(
                    e.file_type().is_file(),
                    "Cannot move the link at {}",
                    e.path().display()
                );
                fs::copy(e.path(), &to)?;
            }
        }
        Ok(())
    };
    if let Err(e) = copy() {
        let _ = if dst.is_dir() {
            fs::remove_dir_all(dst)
        } else {
            fs::remove_file(dst)
        };
        return Err(e);
    }
    if src.is_dir() {
        fs::remove_dir_all(src)?
    } else {
        fs::remove_file(src)?
    }
    Ok(())
}
fn relink(source: &Path, links: &[PathBuf]) -> Result<()> {
    for l in links {
        unlink(l)?;
        link(source, l)?;
    }
    Ok(())
}
/// SKILL.md text with another `name` in its front matter, if it has one.
fn with_name(text: &str, name: &str) -> Option<String> {
    let mut at = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let body = line.trim_end();
        if (n == 0) != (body == "---") {
            return None;
        }
        if body.starts_with("name:") {
            let end = &line[body.len()..];
            let rest = &text[at + line.len()..];
            return Some(format!("{}name: {name}{end}{rest}", &text[..at]));
        }
        at += line.len();
    }
    None
}
fn yaml(path: &Path) -> serde_yaml_ng::Value {
    serde_yaml_ng::from_str(&fs::read_to_string(path).unwrap_or_default()).unwrap_or_default()
}
impl Library {
    pub fn open() -> Result<Self> {
        let home = dirs::home_dir().context("No home directory")?;
        let mut lib = Self::at(&home)?;
        for (provider, key) in [("Codex", "CODEX_HOME"), ("Claude", "CLAUDE_CONFIG_DIR")] {
            if let Some(value) = env::var_os(key).filter(|v| !v.is_empty()) {
                lib.roots.insert(provider.into(), PathBuf::from(value));
            }
        }
        if let Some(v) = env::var_os("XDG_CONFIG_HOME") {
            lib.roots
                .insert("OpenCode".into(), PathBuf::from(v).join("opencode"));
        }
        Ok(lib)
    }
    pub fn at(home: &Path) -> Result<Self> {
        let data = home.join(".ostrata");
        let roots = PROVIDERS
            .into_iter()
            .zip([
                ".codex",
                ".claude",
                ".agents",
                ".omp/agent",
                ".pi/agent",
                ".config/opencode",
            ])
            .map(|(p, d)| (p.to_owned(), home.join(d)))
            .collect();
        let config: Config = json(&data.join("config.json"))?;
        Ok(Self {
            saved: std::cell::RefCell::new(config.clone()),
            config,
            data,
            roots,
        })
    }
    pub fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.data)?;
        let f = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.data.join("lock"))?;
        fs2::FileExt::try_lock_exclusive(&f).context("Another Ostrata operation is running")?;
        ensure!(
            json::<Config>(&self.data.join("config.json"))? == *self.saved.borrow(),
            "Settings changed in another process. Reload the library."
        );
        Ok(f)
    }
    pub fn persist(&self) -> Result<()> {
        write_json(&self.data.join("config.json"), &self.config)?;
        self.saved.replace(self.config.clone());
        Ok(())
    }
    pub fn shown(&self, p: &str) -> bool {
        !self.config.ignored.contains(p)
    }
    pub fn prompt(&self, p: &str) -> PathBuf {
        self.roots[p].join(if p == "Claude" {
            "CLAUDE.md"
        } else {
            "AGENTS.md"
        })
    }
    pub fn skill(&self, p: &str, name: &str) -> PathBuf {
        self.roots[p].join("skills").join(name)
    }
    pub fn create(&self, name: &str, p: &str) -> Result<PathBuf> {
        valid(name)?;
        let folder = self.skill(p, name);
        ensure!(
            !exists(&folder),
            "A skill called {name} already exists in {p}"
        );
        fs::create_dir_all(folder.parent().unwrap())?;
        fs::create_dir(&folder)?;
        let path = folder.join(SKILL);
        atomic(
            &path,
            format!("---\nname: {name}\ndescription: \n---\n\n").as_bytes(),
        )?;
        Ok(path.canonicalize()?)
    }
    pub fn assign(&mut self, item: &Item, tag: &str) -> Result<()> {
        valid(tag)?;
        valid(&item.name)?;
        ensure!(
            item.path.ends_with(SKILL) || item.off(),
            "Only complete skill folders can be tagged"
        );
        ensure!(!item.prompt, "Tags are for skills");
        if let Some(src) = self.config.sources.get(&item.name) {
            ensure!(
                src == item.folder(),
                "A separate copy with this name is already tagged"
            );
        }
        self.config.tags.insert(tag.into());
        let tags = self.config.assigned.entry(item.name.clone()).or_default();
        let key = format!("{tag}/{}", item.name);
        if tags.remove(tag) {
            self.config.removed.insert(key);
        } else {
            tags.insert(tag.into());
            self.config.removed.remove(&key);
        }
        self.config
            .sources
            .insert(item.name.clone(), item.folder().into());
        self.persist()
    }
    pub fn tags(&self, item: &Item) -> Names {
        if item.prompt
            || self
                .config
                .sources
                .get(&item.name)
                .is_some_and(|p| p != item.folder())
        {
            return Names::new();
        }
        self.config
            .assigned
            .get(&item.name)
            .cloned()
            .unwrap_or_default()
    }
    /// Harness that new, downloaded and merged skills belong to.
    pub fn main(&self) -> &str {
        let preferred = self.config.primary.as_str();
        PROVIDERS
            .into_iter()
            .find(|p| *p == preferred && self.shown(p))
            .or_else(|| PROVIDERS.into_iter().find(|p| self.shown(p)))
            .unwrap_or("Codex")
    }
    pub fn link_targets(&self) -> Names {
        self.config.link_targets.clone().unwrap_or_else(|| {
            if self.config.links {
                Names::from([self.peer().into()])
            } else {
                Names::new()
            }
        })
    }
    /// Harness that synced skills are also linked into.
    pub fn peer(&self) -> &'static str {
        if self.main() == "Claude" {
            "Codex"
        } else {
            "Claude"
        }
    }
    /// Where a harness keeps (or would keep) this skill or prompt.
    pub fn location(&self, item: &Item, p: &str) -> PathBuf {
        if item.prompt {
            self.prompt(p)
        } else {
            self.skill(p, &item.name)
        }
    }
    /// This harness's own paths that resolve to the item.
    fn own(&self, item: &Item, p: &str) -> Vec<PathBuf> {
        let mut paths = vec![self.location(item, p)];
        for r in &item.routes {
            if r.provider == p && r.path.starts_with(&self.roots[p]) && !paths.contains(&r.path) {
                paths.push(r.path.clone());
            }
        }
        paths.retain(|l| l.canonicalize().is_ok_and(|l| l == item.source()));
        paths
    }
    pub fn place(&self, item: &Item, p: &str) -> Place {
        let own = self.own(item, p);
        if !own.is_empty() {
            return if own.iter().all(|l| l.is_symlink()) {
                Place::Linked
            } else {
                Place::Main
            };
        }
        let dest = self.location(item, p);
        if dest.exists() {
            Place::Separate
        } else if exists(&dest) {
            Place::Broken
        } else if item.path.exists() && item.routes.iter().any(|r| r.provider == p) {
            Place::Inherited
        } else {
            Place::Absent
        }
    }
    /// Every known link to the item, including those of hidden harnesses.
    fn links(&self, item: &Item) -> Vec<PathBuf> {
        let mut all: Vec<_> = item.routes.iter().map(|r| r.path.clone()).collect();
        for p in PROVIDERS {
            all.extend(self.own(item, p));
        }
        all.sort();
        all.dedup();
        all.retain(|l| l.is_symlink() && l.canonicalize().is_ok_and(|l| l == item.source()));
        all
    }
    fn retarget(&mut self, name: &str, from: &Path, to: &Path) -> Result<()> {
        if self.config.sources.get(name).is_some_and(|s| s == from) {
            self.config.sources.insert(name.into(), to.into());
            self.persist()?;
        }
        Ok(())
    }
    /// Turn an item on or off for one harness.
    pub fn route(&mut self, item: &Item, p: &str) -> Result<()> {
        ensure!(
            self.roots.contains_key(p) && (!item.prompt || p != "Agents"),
            "Invalid target"
        );
        let dest = self.location(item, p);
        match self.place(item, p) {
            Place::Absent => link(item.source(), &dest),
            Place::Broken => {
                ensure!(item.path.exists(), "Create the source first");
                unlink(&dest)?;
                link(item.source(), &dest)
            }
            Place::Linked => self.own(item, p).iter().try_for_each(|l| unlink(l)),
            Place::Main => {
                // The files have to live somewhere, so hand them to a linked harness.
                let mut heirs: Vec<_> = PROVIDERS
                    .into_iter()
                    .filter(|q| {
                        *q != p
                            && self.place(item, q) == Place::Linked
                            && self.location(item, q).is_symlink()
                    })
                    .collect();
                heirs.sort_by_key(|q| (*q != self.main(), !self.shown(q)));
                let heir = heirs.first().with_context(|| {
                    format!("{p} holds the only copy. Turn on another harness first.")
                })?;
                self.relocate(item, heir, false)
            }
            Place::Inherited => bail!(
                "{p} reads this from {}. Turn it off there.",
                item.routes
                    .iter()
                    .find(|r| r.provider == p)
                    .map(|r| r.path.display().to_string())
                    .unwrap_or_default()
            ),
            Place::Separate => bail!("{p} already has its own copy at {}", dest.display()),
        }
    }
    /// Move the real files into another harness's folder and link the old place to it.
    pub fn set_main(&mut self, item: &Item, p: &str) -> Result<()> {
        ensure!(
            self.roots.contains_key(p) && (!item.prompt || p != "Agents"),
            "Invalid target"
        );
        self.relocate(item, p, true)
    }
    fn relocate(&mut self, item: &Item, p: &str, keep_link: bool) -> Result<()> {
        ensure!(item.path.exists(), "Create the source first");
        let src = item.source().to_owned();
        let dst = self.location(item, p);
        match self.place(item, p) {
            Place::Main => bail!("{p} already holds the main copy"),
            Place::Separate => bail!("{p} already has its own copy at {}", dst.display()),
            _ => {}
        }
        // A harness folder that is itself a link shares every skill with its target.
        let parent = dst.parent().context("Missing parent")?;
        fs::create_dir_all(parent)?;
        ensure!(
            parent.canonicalize()?.join(dst.file_name().unwrap()) != src,
            "{p} shares its whole folder with another harness"
        );
        let links: Vec<_> = self.links(item).into_iter().filter(|l| *l != dst).collect();
        let linked = exists(&dst);
        if linked {
            unlink(&dst)?;
        }
        if let Err(e) = relocate(&src, &dst) {
            if linked {
                link(&src, &dst)?;
            }
            return Err(e);
        }
        self.retarget(&item.name, &src, &dst.canonicalize()?)?;
        if keep_link {
            link(&dst, &src)?;
        }
        relink(&dst, &links)
    }
    /// Rename a skill: its folder, every link, its tags and the name in SKILL.md.
    /// Returns the new path of the skill file.
    pub fn rename(&mut self, item: &Item, new: &str) -> Result<PathBuf> {
        valid(new)?;
        ensure!(!item.prompt, "Only skills can be renamed");
        ensure!(item.name != new, "{new} already has this name");
        ensure!(
            copies(&self.items()?, item).len() < 2,
            "{} has separate copies. Keep one of them first.",
            item.name
        );
        let old = item.source().to_owned();
        // A skill can also live outside the harnesses. Then only its links are renamed.
        let owned = item
            .routes
            .iter()
            .any(|r| !r.path.is_symlink() && r.path.canonicalize().is_ok_and(|p| p == old));
        let dst = if owned {
            old.with_file_name(new)
        } else {
            old.clone()
        };
        let mut links = BTreeSet::new();
        for l in self.links(item) {
            // Harness folders can be links themselves, so one link may be listed twice.
            if l.file_name().is_some_and(|n| n == item.name.as_str()) {
                links.insert(l.parent().unwrap().canonicalize()?.join(&item.name));
            }
        }
        for path in PROVIDERS
            .into_iter()
            .map(|p| self.skill(p, new))
            .chain(links.iter().map(|l| l.with_file_name(new)))
            .chain(owned.then(|| dst.clone()))
        {
            ensure!(!exists(&path), "{} already exists", path.display());
        }
        let text = item.text()?;
        if owned {
            fs::rename(&old, &dst)?;
        }
        for l in &links {
            unlink(l)?;
            link(&dst, &l.with_file_name(new))?;
        }
        let file = if owned {
            dst.join(item.path.file_name().unwrap())
        } else {
            item.path.clone()
        };
        if let Some(text) = with_name(&text, new) {
            atomic(&file, text.as_bytes())?;
        }
        let cfg = &mut self.config;
        if cfg.sources.get(&item.name).is_some_and(|s| *s == old) {
            cfg.sources.remove(&item.name);
            cfg.sources.insert(new.into(), dst);
            let tags = cfg.assigned.remove(&item.name).unwrap_or_default();
            for t in &tags {
                // The next sync takes the old name off GitHub.
                cfg.removed.insert(format!("{t}/{}", item.name));
                cfg.removed.remove(&format!("{t}/{new}"));
            }
            cfg.assigned.insert(new.into(), tags);
            self.persist()?;
        }
        Ok(file)
    }
    /// Replace whatever sits at `dest` with a link to `keep`. Returns the backup.
    fn supplant(&self, keep: &Item, dest: &Path, label: &str) -> Result<PathBuf> {
        ensure!(keep.path.exists(), "Save the source first");
        ensure!(
            dest.exists() && !dest.is_symlink() && dest.canonicalize()? != keep.source(),
            "Destination changed. Reload first."
        );
        let backup = self.data.join("backups").join(format!(
            "{}-{label}-{}",
            chrono::Utc::now().timestamp_millis(),
            dest.file_name().unwrap().to_string_lossy()
        ));
        relocate(dest, &backup)?;
        if let Err(e) = link(keep.source(), dest) {
            relocate(&backup, dest)?;
            return Err(e);
        }
        Ok(backup)
    }
    /// Back up one harness's separate copy and link it to `keep`.
    pub fn replace(&mut self, keep: &Item, p: &str) -> Result<PathBuf> {
        ensure!(
            self.roots.contains_key(p) && (!keep.prompt || p != "Agents"),
            "Invalid target"
        );
        let dest = self.location(keep, p);
        ensure!(
            self.place(keep, p) == Place::Separate,
            "{p} has no separate copy"
        );
        if let Some(copy) = self
            .items()?
            .into_iter()
            .find(|i| i.prompt == keep.prompt && dest.canonicalize().is_ok_and(|d| d == i.source()))
        {
            return self.absorb(keep, &copy);
        }
        self.supplant(keep, &dest, p)
    }
    fn absorb(&mut self, keep: &Item, copy: &Item) -> Result<PathBuf> {
        let dest = copy.source().to_owned();
        ensure!(
            copy.routes
                .iter()
                .any(|r| r.path.canonicalize().is_ok_and(|p| p == dest)),
            "{} links to a custom file. Replace it by hand.",
            copy.name
        );
        let links = self.links(copy);
        let label = copy.routes.first().map_or("copy", |r| r.provider.as_str());
        let backup = self.supplant(keep, &dest, label)?;
        self.retarget(&copy.name, &dest, keep.source())?;
        relink(keep.source(), &links)?;
        Ok(backup)
    }
    /// Keep one copy and turn every other one into a link to it. Returns the backups.
    pub fn merge(&mut self, keep: &Item, items: &[Item]) -> Result<Vec<PathBuf>> {
        copies(items, keep)
            .into_iter()
            .filter(|n| items[*n].path != keep.path)
            .map(|n| self.absorb(keep, &items[n]))
            .collect()
    }
    /// The copy that should win by default: the one in the main harness.
    pub fn lead(&self, items: &[Item], item: &Item) -> Option<usize> {
        let all = copies(items, item);
        all.iter()
            .copied()
            .find(|n| self.place(&items[*n], self.main()) == Place::Main)
            .or_else(|| all.first().copied())
    }
    pub fn items(&self) -> Result<Vec<Item>> {
        let omp = yaml(&self.roots["OMP"].join("config.yml"));
        let codex = fs::read_to_string(self.roots["Codex"].join("config.toml"))
            .unwrap_or_default()
            .parse::<toml::Table>()
            .unwrap_or_default();
        let claude: serde_json::Value =
            json(&self.roots["Claude"].join("settings.json")).unwrap_or_default();
        let mut dirs: Vec<_> = PROVIDERS
            .iter()
            .map(|p| (*p, self.roots[*p].join("skills")))
            .collect();
        dirs.push(("OpenCode", self.roots["OpenCode"].join("skill")));
        dirs.push(("Codex", self.roots["Agents"].join("skills")));
        for p in ["Claude", "Codex", "Pi", "Agents"] {
            if omp["skills"][format!("enable{p}User")].as_bool() == Some(true) {
                dirs.push(("OMP", self.roots[p].join("skills")));
            }
        }
        for value in omp["skills"]["customDirectories"]
            .as_sequence()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let path = value
                .strip_prefix("~/")
                .map(|v| self.data.parent().unwrap().join(v))
                .unwrap_or_else(|| PathBuf::from(value));
            if path.is_absolute() {
                dirs.push(("OMP", path))
            }
        }
        let mut map: BTreeMap<PathBuf, Item> = BTreeMap::new();
        for (provider, root) in dirs {
            if !self.shown(provider) || !root.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&root)?.flatten() {
                let folder = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let file = if folder.join(OFF).is_file() {
                    folder.join(OFF)
                } else {
                    folder.join(SKILL)
                };
                if !file.is_file() {
                    continue;
                }
                let path = file.canonicalize()?;
                let text = fs::read_to_string(&path)
                    .unwrap_or_default()
                    .replace("\r\n", "\n");
                let meta: serde_yaml_ng::Value = text
                    .strip_prefix("---\n")
                    .and_then(|s| s.split_once("\n---"))
                    .and_then(|(s, _)| serde_yaml_ng::from_str(s).ok())
                    .unwrap_or_default();
                let mode = match provider {
                    _ if path.ends_with(OFF) => "Off",
                    "Codex" => {
                        let disabled = codex
                            .get("skills")
                            .and_then(|v| v.get("config"))
                            .and_then(|v| v.as_array())
                            .is_some_and(|a| {
                                a.iter().any(|c| {
                                    c.get("enabled").and_then(|v| v.as_bool()) == Some(false)
                                        && (c.get("name").and_then(|v| v.as_str()) == Some(&name)
                                            || c.get("path").and_then(|v| v.as_str()).is_some_and(
                                                |s| {
                                                    [&file, &folder, &path]
                                                        .iter()
                                                        .any(|p| p.as_path() == Path::new(s))
                                                },
                                            ))
                                })
                            });
                        if disabled{"Disabled"}else if yaml(&folder.join("agents/openai.yaml"))["policy"]["allow_implicit_invocation"].as_bool()==Some(false){"Manual"}else{"Auto"}
                    }
                    "Agents" => "Shared",
                    "OpenCode" => "Unknown",
                    "OMP"
                        if omp["skills"]["enabled"].as_bool() == Some(false)
                            || omp["disabledExtensions"].as_sequence().is_some_and(|a| {
                                a.iter()
                                    .any(|x| x.as_str() == Some(&format!("skill:{name}")))
                            }) =>
                    {
                        "Disabled"
                    }
                    "Claude"
                        if matches!(
                            claude["skillOverrides"][&name].as_str(),
                            Some("off" | "disabled")
                        ) =>
                    {
                        "Disabled"
                    }
                    "Claude" if claude["skillOverrides"][&name] == "user-invocable-only" => {
                        "Manual"
                    }
                    _ if meta["disable-model-invocation"].as_bool() == Some(true)
                        || (provider == "OMP" && meta["hide"].as_bool() == Some(true)) =>
                    {
                        "Manual"
                    }
                    "Claude" if meta["user-invocable"].as_bool() == Some(false) => "Model only",
                    _ => "Auto",
                };
                let item = map.entry(path.clone()).or_insert_with(|| Item {
                    name,
                    path,
                    routes: vec![],
                    prompt: false,
                    description: meta["description"].as_str().unwrap_or("").into(),
                });
                if !item
                    .routes
                    .iter()
                    .any(|r| r.provider == provider && r.path == folder)
                {
                    item.routes.push(Route {
                        provider: provider.into(),
                        linked: folder.is_symlink() || file.is_symlink() || root.is_symlink(),
                        path: folder,
                        mode: mode.into(),
                    });
                }
            }
        }
        let mut items: Vec<_> = map.into_values().collect();
        items.sort_by_key(|i| i.name.to_lowercase());
        for p in PROVIDERS
            .into_iter()
            .filter(|p| *p != "Agents" && self.shown(p))
        {
            let file = self.prompt(p);
            let path = file.canonicalize().unwrap_or_else(|_| file.clone());
            let route = Route {
                provider: p.into(),
                linked: file.is_symlink(),
                path: file.clone(),
                mode: "Global".into(),
            };
            if let Some(i) = items.iter_mut().find(|i| i.prompt && i.path == path) {
                // Harnesses that link to one file share one entry, owner first.
                let at = if route.linked { i.routes.len() } else { 0 };
                i.routes.insert(at, route);
                i.description = "Shared global instructions".into();
                continue;
            }
            items.push(Item {
                name: file.file_name().unwrap().to_string_lossy().into(),
                path,
                prompt: true,
                description: format!("{p} global instructions"),
                routes: vec![route],
            });
        }
        Ok(items)
    }
    pub fn find(&self, name: &str, p: &str) -> Result<Item> {
        for i in self.items()? {
            if (if i.prompt {
                name == "@prompt"
            } else {
                i.name == name
            }) && i.routes.iter().any(|r| r.provider == p)
            {
                return Ok(i);
            }
        }
        bail!("No {name} in {p}")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, Library) {
        let tmp = tempfile::tempdir().unwrap();
        let lib = Library::at(&tmp.path().canonicalize().unwrap()).unwrap();
        (tmp, lib)
    }
    fn skill(lib: &Library, p: &str, text: &str) {
        atomic(&lib.skill(p, "demo").join(SKILL), text.as_bytes()).unwrap();
    }
    fn read(lib: &Library, p: &str) -> String {
        fs::read_to_string(lib.skill(p, "demo").join(SKILL)).unwrap()
    }
    #[test]
    fn merge_keeps_one_and_backs_up_the_rest() {
        let (_tmp, mut lib) = setup();
        skill(&lib, "Codex", "codex");
        skill(&lib, "Claude", "claude");
        link(&lib.skill("Claude", "demo"), &lib.skill("Pi", "demo")).unwrap();
        let copy = lib.find("demo", "Claude").unwrap();
        lib.assign(&copy, "work").unwrap();
        let items = lib.items().unwrap();
        let keep = items[lib.lead(&items, &copy).unwrap()].clone();
        assert_eq!(keep.text().unwrap(), "codex");
        let backups = lib.merge(&keep, &items).unwrap();
        assert_eq!(
            fs::read_to_string(backups[0].join(SKILL)).unwrap(),
            "claude"
        );
        assert_eq!(read(&lib, "Claude"), "codex");
        // Links to the replaced copy follow the kept one directly.
        assert_eq!(
            fs::read_link(lib.skill("Pi", "demo")).unwrap(),
            lib.skill("Codex", "demo")
        );
        let item = lib.find("demo", "Codex").unwrap();
        assert!(lib.tags(&item).contains("work"));
        assert_eq!(copies(&lib.items().unwrap(), &item).len(), 1);
    }
    #[test]
    fn rename_moves_links_tags_and_name() {
        let (_tmp, mut lib) = setup();
        skill(
            &lib,
            "Codex",
            "---\ndescription: a\nname: demo\n---\nname: demo\n",
        );
        let item = lib.find("demo", "Codex").unwrap();
        lib.route(&item, "Claude").unwrap();
        // A hidden harness must not be left with a broken link.
        lib.route(&item, "Pi").unwrap();
        lib.config.ignored.insert("Pi".into());
        lib.assign(&item, "work").unwrap();
        let item = lib.find("demo", "Codex").unwrap();
        fs::create_dir_all(lib.skill("OMP", "taken")).unwrap();
        for bad in ["taken", "demo", "../x", ""] {
            assert!(lib.rename(&item, bad).is_err());
        }
        let path = lib.rename(&item, "better").unwrap();
        assert_eq!(path, lib.skill("Codex", "better").join(SKILL));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "---\ndescription: a\nname: better\n---\nname: demo\n"
        );
        for p in ["Claude", "Pi"] {
            assert!(!exists(&lib.skill(p, "demo")));
            assert_eq!(
                fs::read_link(lib.skill(p, "better")).unwrap(),
                lib.skill("Codex", "better")
            );
        }
        let item = lib.find("better", "Claude").unwrap();
        assert!(lib.tags(&item).contains("work"));
        assert!(lib.config.removed.contains("work/demo"));
        assert!(!lib.config.assigned.contains_key("demo"));
    }
    #[test]
    fn rename_needs_a_single_copy_and_keeps_outside_folders() {
        let (tmp, mut lib) = setup();
        skill(&lib, "Codex", "a");
        skill(&lib, "Claude", "b");
        let item = lib.find("demo", "Codex").unwrap();
        assert!(lib.rename(&item, "better").is_err());
        fs::remove_dir_all(lib.skill("Claude", "demo")).unwrap();
        fs::remove_dir_all(lib.skill("Codex", "demo")).unwrap();
        let outside = tmp.path().canonicalize().unwrap().join("checkout/demo");
        atomic(&outside.join(SKILL), b"plain").unwrap();
        link(&outside, &lib.skill("Codex", "demo")).unwrap();
        let item = lib.find("demo", "Codex").unwrap();
        lib.rename(&item, "better").unwrap();
        assert!(outside.is_dir());
        assert_eq!(
            fs::read_link(lib.skill("Codex", "better")).unwrap(),
            outside
        );
    }
    #[test]
    fn main_can_move_and_turn_off() {
        let (_tmp, mut lib) = setup();
        skill(&lib, "Codex", "x");
        let item = lib.find("demo", "Codex").unwrap();
        assert!(lib.route(&item, "Codex").is_err());
        assert_eq!(read(&lib, "Codex"), "x");
        lib.route(&item, "Claude").unwrap();
        lib.route(&item, "Pi").unwrap();
        lib.config.ignored.insert("Pi".into());
        lib.set_main(&item, "Claude").unwrap();
        let item = lib.find("demo", "Codex").unwrap();
        assert_eq!(lib.place(&item, "Claude"), Place::Main);
        assert_eq!(lib.place(&item, "Codex"), Place::Linked);
        assert_eq!(
            fs::read_link(lib.skill("Pi", "demo")).unwrap(),
            lib.skill("Claude", "demo")
        );
        lib.route(&item, "Claude").unwrap();
        let item = lib.find("demo", "Codex").unwrap();
        assert_eq!(lib.place(&item, "Codex"), Place::Main);
        assert!(!exists(&lib.skill("Claude", "demo")));
        assert_eq!(read(&lib, "Pi"), "x");
    }
    #[test]
    fn inherited_and_shared_folders_are_left_alone() {
        let (_tmp, mut lib) = setup();
        skill(&lib, "Agents", "x");
        let item = lib.find("demo", "Agents").unwrap();
        assert_eq!(lib.place(&item, "Codex"), Place::Inherited);
        assert!(lib.route(&item, "Codex").is_err());
        fs::create_dir_all(&lib.roots["Claude"]).unwrap();
        link(
            &lib.roots["Agents"].join("skills"),
            &lib.roots["Claude"].join("skills"),
        )
        .unwrap();
        let item = lib.find("demo", "Agents").unwrap();
        assert!(lib.route(&item, "Claude").is_err());
        assert!(lib.set_main(&item, "Claude").is_err());
        assert_eq!(read(&lib, "Agents"), "x");
    }
    #[test]
    fn linked_prompts_share_one_entry() {
        let (_tmp, mut lib) = setup();
        for (p, text) in [("Codex", "a"), ("Claude", "b")] {
            atomic(&lib.prompt(p), text.as_bytes()).unwrap();
        }
        let keep = lib.find("@prompt", "Claude").unwrap();
        let items = lib.items().unwrap();
        lib.merge(&keep, &items).unwrap();
        let item = lib.find("@prompt", "Codex").unwrap();
        assert_eq!(item.text().unwrap(), "b");
        assert_eq!(item.routes.len(), 2);
        assert_eq!(item.routes[0].provider, "Claude");
        assert_eq!(copies(&lib.items().unwrap(), &item).len(), 1);
    }
}
