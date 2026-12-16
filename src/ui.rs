use crate::{
    library::*,
    schedule,
    sync::{self, Remote, Report},
};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    component::{
        Theme, ThemeMode,
        input::{Editor, EditorState, Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use std::{collections::BTreeMap, time::Duration};

// Slate greys: soft contrast that is easy to read for a long time.
const INK: u32 = 0xd0d6df;
const DIM: u32 = 0x9da7b5;
const FAINT: u32 = 0x6d7786;
const PANEL: u32 = 0x262b33;
const BASE: u32 = 0x2b3139;
const SURFACE: u32 = 0x30373f;
const RAISED: u32 = 0x3a424d;
const HOVER: u32 = 0x444d59;
const LINE: u32 = 0x3d4550;
const ACCENT: u32 = 0xf0b48c;
const MINT: u32 = 0x9bcfba;
const WARN: u32 = 0xe3c477;
const ERROR: u32 = 0xf2a497;
/// Sidebar width. The main pane and popups start here.
const SIDE: f32 = 440.;
const TAGS: f32 = 116.;
fn tone(provider: &str) -> u32 {
    match provider {
        "Codex" => 0x9bb8ee,
        "Claude" => 0xe5a487,
        "Agents" => 0xd6c681,
        "OMP" => 0xc5aae8,
        "Pi" => 0xe8a0bd,
        _ => 0x85cbd1,
    }
}
fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |w, cx| Tooltip::new(text.clone()).max_w(px(340.)).build(w, cx)
}
fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn hint(s: impl Into<String>) -> Div {
    div()
        .text_color(rgb(DIM))
        .text_size(px(12.))
        .child(s.into())
}
fn glyph(name: &str) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .text_color(rgb(DIM))
        .size(px(16.))
        .flex_shrink_0()
}
fn badge(s: impl Into<String>, tone: u32) -> Div {
    row()
        .rounded_md()
        .px_2()
        .py_1()
        .bg(rgb(RAISED))
        .text_size(px(12.))
        .text_color(rgb(tone))
        .child(s.into())
}
fn spacer() -> Div {
    div().flex_1()
}
fn dot(color: u32) -> Div {
    div()
        .size(px(7.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}
/// Small colored harness name for lists.
fn mark(provider: &str, on: bool) -> Div {
    row()
        .gap_1()
        .text_size(px(11.))
        .text_color(rgb(if on { tone(provider) } else { FAINT }))
        .child(dot(if on { tone(provider) } else { FAINT }).size(px(6.)))
        .child(provider.to_owned())
        .when(!on, |d| d.line_through())
}
fn switch(on: bool) -> Div {
    row()
        .w(px(32.))
        .h(px(18.))
        .px(px(3.))
        .rounded_full()
        .bg(rgb(if on { MINT } else { FAINT }))
        .when(on, |d| d.justify_end())
        .child(
            div()
                .rounded_full()
                .size(px(12.))
                .bg(rgb(if on { 0x23453a } else { INK })),
        )
}
fn period(m: u32) -> String {
    match m {
        720 => "Twice daily · every 12 h".into(),
        1440 => "Daily".into(),
        m if m % 60 == 0 => format!("Every {} h", m / 60),
        _ => format!("Every {m} min"),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    New,
    Places,
    Tag,
    Filter,
}
#[derive(Clone, PartialEq)]
enum RepoState {
    Unknown,
    Checking,
    Invalid(String),
    Found(Remote),
    Failed(String),
}
#[derive(Clone)]
enum Do {
    Page(bool),
    Settings,
    Select(usize),
    Toggle(usize),
    Menu(Menu),
    Close,
    /// Show only skills that a harness has, or only those it lacks.
    Filter(Option<(String, bool)>),
    Create,
    StartRename,
    Rename,
    /// Turn the shown item on or off for one harness.
    Place(String),
    Replace(String),
    MainPlace(String),
    Primary(String),
    /// Keep this copy and link all others to it.
    Keep(usize),
    Compare(usize),
    MergeSame,
    /// Link a harness without a prompt to the existing one.
    Adopt(usize, String),
    OpenSettings,
    Tag(String),
    AddTag,
    Provider(String),
    SyncTag(String),
    Links(String),
    Configure,
    Timer(bool),
    Sync(bool, Option<(Names, bool)>),
    Save,
    Reload,
    Discard,
}
struct Workspace {
    lib: Library,
    items: Vec<Item>,
    selected: usize,
    prompts: bool,
    settings: bool,
    menu: Option<Menu>,
    filter: Option<(String, bool)>,
    /// The title is being edited in place.
    renaming: bool,
    title: Entity<InputState>,
    search: Entity<InputState>,
    name: Entity<InputState>,
    tag: Entity<InputState>,
    repo: Entity<InputState>,
    directory: Entity<InputState>,
    minutes: Entity<InputState>,
    editor: Entity<EditorState>,
    original: String,
    notice: String,
    error: bool,
    busy: bool,
    report: Report,
    /// Keeps shortcuts such as Escape working when no field has focus.
    focus: FocusHandle,
    repo_state: RepoState,
    repo_task: Option<Task<()>>,
    /// Items with separate copies, and whether those copies are identical.
    duplicates: BTreeMap<String, bool>,
    diff: Option<(usize, String)>,
}
/// The synced folder as shown in Settings, where `/` is the top level.
fn folder(cfg: &Config) -> &str {
    if cfg.directory.is_empty() {
        "/"
    } else {
        &cfg.directory
    }
}
fn key(item: &Item) -> &str {
    if item.prompt { "@prompt" } else { &item.name }
}
type Cx<'a> = Context<'a, Workspace>;
fn button(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    icon: &str,
    action: Do,
    cx: &Cx,
) -> Stateful<Div> {
    let label = label.into();
    row()
        .id(id.into())
        .cursor_pointer()
        .flex_shrink_0()
        .justify_center()
        .rounded_md()
        .h(px(32.))
        .px_2()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .hover(|d| d.bg(rgb(HOVER)))
        .when(!icon.is_empty(), |d| d.child(glyph(icon)))
        .when(!label.is_empty(), |d| d.child(label))
        .on_click(cx.listener(move |v, e: &ClickEvent, w, c| {
            let _ = e;
            c.stop_propagation();
            v.act(action.clone(), w, c)
        }))
}
fn primary(id: &'static str, label: &str, action: Do, cx: &Cx) -> Stateful<Div> {
    button(id, label, "", action, cx)
        .px_4()
        .bg(rgb(ACCENT))
        .text_color(rgb(0x2e2620))
        .hover(|d| d.bg(rgb(0xf7c8a8)))
}
fn field(
    placeholder: &'static str,
    value: &str,
    w: &mut Window,
    cx: &mut Cx,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(w, cx)
            .placeholder(placeholder)
            .default_value(value.to_string())
    })
}
fn editor(text: &str, w: &mut Window, cx: &mut Cx) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(w, cx)
            .language("markdown")
            .line_number(true)
            .soft_wrap(true)
            .default_value(text.to_owned())
    })
}
impl Workspace {
    fn new(lib: Library, w: &mut Window, cx: &mut Cx) -> Self {
        let search = field("Search skills or tags…", "", w, cx);
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let cfg = &lib.config;
        let minutes = field("Minutes", &cfg.interval.to_string(), w, cx);
        cx.observe(&minutes, |_, _, cx| cx.notify()).detach();
        let mut v = Self {
            repo: field("owner/repository or GitHub link", &cfg.repo, w, cx),
            directory: field("skills", folder(cfg), w, cx),
            minutes,
            name: field("Skill name", "", w, cx),
            tag: field("New tag", "", w, cx),
            report: json(&lib.data.join("last.json")).unwrap_or_default(),
            lib,
            search,
            editor: editor("", w, cx),
            items: vec![],
            selected: 0,
            prompts: false,
            settings: false,
            menu: None,
            filter: None,
            renaming: false,
            title: field("Skill name", "", w, cx),
            original: String::new(),
            notice: String::new(),
            busy: false,
            error: false,
            focus: cx.focus_handle(),
            repo_state: RepoState::Unknown,
            repo_task: None,
            duplicates: BTreeMap::new(),
            diff: None,
        };
        for (input, action) in [
            (&v.name, Do::Create),
            (&v.title, Do::Rename),
            (&v.tag, Do::AddTag),
            (&v.repo, Do::Configure),
            (&v.directory, Do::Configure),
            (&v.minutes, Do::Timer(true)),
        ] {
            cx.subscribe_in(input, w, move |v, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    v.act(action.clone(), w, cx)
                }
            })
            .detach();
        }
        cx.subscribe_in(&v.search, w, |v, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::PressEnter { .. })
                && let Some(n) = v.visible(cx).first().copied()
            {
                v.act(Do::Select(n), w, cx)
            }
        })
        .detach();
        cx.subscribe_in(&v.repo, w, |v, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::Change) {
                v.check_repo(Duration::from_millis(500), w, cx)
            }
        })
        .detach();
        cx.observe(&v.directory, |_, _, cx| cx.notify()).detach();
        if let Err(e) = v.reload(w, cx) {
            v.fail(e);
        }
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |v, cx| {
                if v.dirty(cx) || v.busy {
                    v.notice =
                        "Save or discard your changes and wait for sync before closing.".into();
                    v.error = true;
                    cx.notify();
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        v
    }
    /// Look the typed repository up on GitHub once typing pauses.
    fn check_repo(&mut self, delay: Duration, w: &mut Window, cx: &mut Cx) {
        let text = self.repo.read(cx).value().to_string();
        self.repo_task = None;
        if text.trim().is_empty() {
            self.repo_state = RepoState::Unknown;
            return cx.notify();
        }
        self.repo_state = RepoState::Checking;
        cx.notify();
        // Replacing the task drops the previous one, so only the latest text counts.
        self.repo_task = Some(cx.spawn_in(w, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let state = match sync::parse_repo(&text) {
                Err(e) => RepoState::Invalid(e.to_string()),
                Ok(repo) => {
                    let shown = repo.clone();
                    let _ = this.update_in(cx, |v, w, cx| {
                        if v.repo.read(cx).value().as_ref() != shown {
                            v.repo.update(cx, |s, c| s.set_value(shown, w, c))
                        }
                    });
                    let found = cx
                        .background_executor()
                        .spawn(async move { sync::lookup(&repo) })
                        .await;
                    match found {
                        Ok(found) => RepoState::Found(found),
                        Err(e) => RepoState::Failed(format!("{e:#}")),
                    }
                }
            };
            let _ = this.update(cx, |v, cx| {
                v.repo_state = state;
                cx.notify()
            });
        }));
    }
    fn open_settings(&mut self, w: &mut Window, cx: &mut Cx) {
        self.settings = true;
        self.tag.update(cx, |s, c| s.set_value("", w, c));
        self.report = json(&self.lib.data.join("last.json")).unwrap_or_default();
        self.check_repo(Duration::ZERO, w, cx);
    }
    fn lead(&self, n: usize) -> usize {
        if self.items[n].prompt {
            return n;
        }
        self.lib.lead(&self.items, &self.items[n]).unwrap_or(n)
    }
    fn group(&self, n: usize) -> Vec<usize> {
        if self.items[n].prompt {
            vec![n]
        } else {
            copies(&self.items, &self.items[n])
        }
    }
    /// Whether a harness can use this row's skill or prompt.
    fn active(&self, n: usize, p: &str) -> bool {
        self.group(n)
            .iter()
            .filter(|c| self.items[**c].path.exists())
            .flat_map(|c| &self.items[*c].routes)
            .any(|r| r.provider == p && !matches!(r.mode.as_str(), "Disabled" | "Off"))
    }
    /// Visible harnesses on this computer that lack this skill.
    fn missing(&self, n: usize) -> Vec<&'static str> {
        PROVIDERS
            .into_iter()
            .filter(|p| self.lib.shown(p) && self.lib.roots[*p].is_dir() && !self.active(n, p))
            .collect()
    }
    /// List rows after search and filter. Copies of a skill share one row.
    fn visible(&self, cx: &App) -> Vec<usize> {
        let q = self.search.read(cx).value().trim().to_lowercase();
        (0..self.items.len())
            .filter(|n| {
                let item = &self.items[*n];
                if self.prompts != item.prompt || self.lead(*n) != *n {
                    return false;
                }
                let mut text = format!("{} {}", item.name, item.description);
                for c in self.group(*n) {
                    let c = &self.items[c];
                    for r in &c.routes {
                        text += &format!(" {}", r.provider);
                    }
                    for t in self.lib.tags(c) {
                        text += &format!(" {t}");
                    }
                }
                let shown = match &self.filter {
                    None => true,
                    Some((p, missing)) => self.active(*n, p) != *missing,
                };
                shown && text.to_lowercase().contains(&q)
            })
            .collect()
    }
    fn find_duplicates(&mut self) {
        self.duplicates.clear();
        for item in &self.items {
            if self.duplicates.contains_key(key(item)) {
                continue;
            }
            let all = copies(&self.items, item);
            if all.len() > 1 {
                let first = &self.items[all[0]];
                let same = all[1..].iter().all(|n| {
                    let other = &self.items[*n];
                    other.off() == first.off() && sync::identical(first.source(), other.source())
                });
                self.duplicates.insert(key(item).into(), same);
            }
        }
    }
    fn same_skills(&self) -> Vec<String> {
        self.duplicates
            .iter()
            .filter(|(name, same)| **same && *name != "@prompt")
            .map(|(name, _)| name.clone())
            .collect()
    }
    fn tilde(&self, path: &std::path::Path) -> String {
        path.to_string_lossy()
            .replace(&*self.lib.data.parent().unwrap().to_string_lossy(), "~")
    }
    fn dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).value().as_ref() != self.original
    }
    fn clean(&self, cx: &App) -> Result<()> {
        ensure!(!self.dirty(cx), "Save or discard your edits first.");
        Ok(())
    }
    fn fail(&mut self, e: anyhow::Error) {
        self.error = true;
        self.notice = format!("{e:#}");
    }
    fn load(&mut self, n: usize, w: &mut Window, cx: &mut Cx) -> Result<()> {
        let text = self
            .items
            .get(n)
            .map(Item::text)
            .transpose()?
            .unwrap_or_default();
        self.selected = n;
        self.renaming = false;
        self.diff = None;
        self.original = text;
        self.editor = editor(&self.original, w, cx);
        cx.observe(&self.editor, |_, _, cx| cx.notify()).detach();
        Ok(())
    }
    fn reload(&mut self, w: &mut Window, cx: &mut Cx) -> Result<()> {
        let prior = self.items.get(self.selected).cloned();
        self.items = self.lib.items()?;
        self.find_duplicates();
        let find = |test: &dyn Fn(&Item, &Item) -> bool| {
            let p = prior.as_ref()?;
            self.items
                .iter()
                .position(|i| i.prompt == self.prompts && p.prompt == i.prompt && test(i, p))
        };
        let n = find(&|i, p| {
            if i.prompt {
                i.routes.iter().any(|r| r.provider == p.routes[0].provider)
            } else {
                p.folder() == i.folder()
            }
        })
        // Merging or moving changes the folder but not the name.
        .or_else(|| find(&|i, p| !i.prompt && i.name == p.name).map(|n| self.lead(n)))
        .or_else(|| {
            let first = self.items.iter().position(|i| i.prompt == self.prompts)?;
            Some(self.lead(first))
        })
        .unwrap_or(usize::MAX);
        self.load(n, w, cx)
    }
    fn act(&mut self, action: Do, w: &mut Window, cx: &mut Cx) {
        self.notice.clear();
        self.error = false;
        let menu = self.menu;
        if let Err(e) = self.perform(action, w, cx) {
            // Keep the popup open so the input can be corrected.
            self.menu = menu;
            self.fail(e)
        }
        cx.notify();
    }
    fn persist(&self) -> Result<()> {
        let _lock = self.lib.lock()?;
        self.lib.persist()
    }
    fn perform(&mut self, a: Do, w: &mut Window, cx: &mut Cx) -> Result<()> {
        if matches!(a, Do::Close) {
            self.menu = None;
            self.renaming = false;
            return Ok(());
        }
        ensure!(!self.busy, "Sync in progress");
        if let Do::Menu(m) = a {
            self.menu = Some(m);
            let input = match m {
                Menu::New => Some(&self.name),
                Menu::Tag => Some(&self.tag),
                _ => None,
            };
            if let Some(input) = input {
                input.update(cx, |s, c| {
                    s.set_value("", w, c);
                    s.focus(w, c)
                });
            } else {
                self.focus.focus(w, cx);
            }
            return Ok(());
        }
        self.menu = None;
        if matches!(a, Do::Save) {
            let i = self.items.get(self.selected).context("Nothing to save")?;
            let text = self.editor.read(cx).value().to_string();
            let _lock = self.lib.lock()?;
            i.save(&self.original, &text)?;
            self.original = text;
            if let Some(updated) = self
                .lib
                .items()?
                .into_iter()
                .find(|x| x.path == i.path && x.routes[0].provider == i.routes[0].provider)
            {
                self.items[self.selected] = updated;
            }
            self.diff = None;
            self.find_duplicates();
            self.notice.clear();
            return Ok(());
        }
        if matches!(a, Do::Discard) {
            return self.reload(w, cx);
        }
        // These leave the open file alone, so unsaved edits can stay.
        if !matches!(
            a,
            Do::Settings
                | Do::OpenSettings
                | Do::Filter(_)
                | Do::Tag(_)
                | Do::AddTag
                | Do::SyncTag(_)
                | Do::Links(_)
                | Do::Primary(_)
                | Do::Configure
                | Do::Compare(_)
        ) {
            self.clean(cx)?;
        }
        match a {
            Do::Settings => {
                if self.settings {
                    self.settings = false
                } else {
                    self.open_settings(w, cx)
                }
            }
            Do::OpenSettings => self.open_settings(w, cx),
            Do::Page(p) => {
                self.settings = false;
                self.prompts = p;
                self.filter = None;
                self.search.update(cx, |s, c| s.set_value("", w, c));
                self.reload(w, cx)?;
            }
            Do::Select(n) => {
                self.settings = false;
                self.load(n, w, cx)?;
            }
            Do::Toggle(n) => {
                let _lock = self.lib.lock()?;
                let off = self.items[n].off();
                // Separate copies would otherwise stay active in other harnesses.
                for c in self.group(n) {
                    if self.items[c].off() == off {
                        self.items[c].toggle()?;
                    }
                }
                self.reload(w, cx)?;
            }
            Do::Filter(s) => {
                self.filter = s;
            }
            Do::Create => {
                let name = self.name.read(cx).value().trim().to_owned();
                let _lock = self.lib.lock()?;
                valid(&name)?;
                ensure!(
                    !self.items.iter().any(|i| !i.prompt && i.name == name),
                    "A skill called {name} already exists"
                );
                let provider = self.lib.main().to_owned();
                let path = self.lib.create(&name, &provider)?;
                self.settings = false;
                self.prompts = false;
                self.filter = None;
                self.name.update(cx, |s, c| s.set_value("", w, c));
                self.search.update(cx, |s, c| s.set_value("", w, c));
                self.reload(w, cx)?;
                if let Some(n) = self.items.iter().position(|i| i.path == path) {
                    self.load(n, w, cx)?;
                }
            }
            Do::StartRename => {
                let name = self.items[self.selected].name.clone();
                self.title.update(cx, |s, c| {
                    s.set_value(name, w, c);
                    s.focus(w, c)
                });
                self.renaming = true;
            }
            Do::Rename => {
                let item = self.items[self.selected].clone();
                let name = self.title.read(cx).value().trim().to_owned();
                if name == item.name {
                    self.renaming = false;
                    return Ok(());
                }
                let _lock = self.lib.lock()?;
                let path = self.lib.rename(&item, &name)?;
                self.reload(w, cx)?;
                if let Some(n) = self.items.iter().position(|i| i.path == path) {
                    self.load(n, w, cx)?;
                }
                self.notice = format!("Renamed {} to {name}", item.name);
            }
            Do::Place(p) => {
                let _lock = self.lib.lock()?;
                let item = self.items[self.selected].clone();
                let place = self.lib.place(&item, &p);
                let own = matches!(place, Place::Main | Place::Linked);
                let alone = !PROVIDERS
                    .iter()
                    .any(|q| *q != p && self.lib.place(&item, q) == Place::Linked);
                let mut note = String::new();
                if place == Place::Separate {
                    let dest = self.lib.location(&item, &p).canonicalize()?;
                    let n = self
                        .items
                        .iter()
                        .position(|i| i.source() == dest)
                        .with_context(|| {
                            format!("{p} has another file there. Open Manage to replace it.")
                        })?;
                    return self.load(n, w, cx);
                } else if own && !item.prompt && (item.off() || (place == Place::Main && alone)) {
                    // The only harness left: turn the skill itself off or back on.
                    item.toggle()?;
                } else if place == Place::Absent
                    && p == self.lib.main()
                    && PROVIDERS
                        .iter()
                        .any(|q| self.lib.place(&item, q) == Place::Main)
                {
                    // Back on in the preferred harness: the real files return there.
                    self.lib.set_main(&item, &p)?;
                } else {
                    self.lib.route(&item, &p)?;
                    if place == Place::Main {
                        note = format!("Turned off for {p}. The files moved to a linked harness.");
                    }
                }
                self.reload(w, cx)?;
                if own
                    && let Some(i) = self.items.get(self.selected)
                    && self.lib.place(i, &p) == Place::Inherited
                {
                    let via = i.routes.iter().find(|r| r.provider == p).unwrap();
                    note = format!(
                        "{p} still reads this from {}. Turn it off there too.",
                        self.tilde(&via.path)
                    );
                }
                self.notice = note;
            }
            Do::Replace(p) => {
                let _lock = self.lib.lock()?;
                let item = self.items[self.selected].clone();
                let backup = self.lib.replace(&item, &p)?;
                self.reload(w, cx)?;
                self.notice = format!("Linked. Old copy saved at {}", self.tilde(&backup));
            }
            Do::MainPlace(p) => {
                let _lock = self.lib.lock()?;
                let item = self.items[self.selected].clone();
                self.lib.set_main(&item, &p)?;
                self.reload(w, cx)?;
                self.menu = Some(Menu::Places);
            }
            Do::Primary(p) => {
                self.lib.config.primary = p;
                self.persist()?;
            }
            Do::Keep(n) => {
                let _lock = self.lib.lock()?;
                let keep = self.items[n].clone();
                let done = self.lib.merge(&keep, &self.items);
                // Earlier copies may be linked even if a later one failed.
                self.selected = n;
                self.reload(w, cx)?;
                let backups = done?;
                self.notice = format!(
                    "Linked to one copy. Replaced files saved at {}",
                    backups
                        .iter()
                        .map(|b| self.tilde(b))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            Do::MergeSame => {
                let _lock = self.lib.lock()?;
                let mut count = 0;
                let mut failed = None;
                for name in self.same_skills() {
                    let item = self.items.iter().find(|i| !i.prompt && i.name == name);
                    let Some(n) = item.and_then(|i| self.lib.lead(&self.items, i)) else {
                        continue;
                    };
                    let keep = self.items[n].clone();
                    match self.lib.merge(&keep, &self.items) {
                        Ok(_) => count += 1,
                        Err(e) => failed = Some(e.context(format!("Could not link {name}"))),
                    }
                }
                self.reload(w, cx)?;
                if let Some(e) = failed {
                    return Err(e);
                }
                self.notice = format!(
                    "Linked {count} skill{}. Old copies saved in ~/.ostrata/backups",
                    if count == 1 { "" } else { "s" }
                );
            }
            Do::Compare(n) => {
                self.diff = if self.diff.as_ref().is_some_and(|(d, _)| *d == n) {
                    None
                } else {
                    let text =
                        sync::compare(self.items[self.selected].source(), self.items[n].source())?;
                    Some((
                        n,
                        if text.is_empty() {
                            "Same files. Only one of the copies is turned off.".into()
                        } else {
                            text
                        },
                    ))
                };
            }
            Do::Adopt(n, p) => {
                let _lock = self.lib.lock()?;
                let item = self.items[n].clone();
                self.lib.route(&item, &p)?;
                self.reload(w, cx)?;
            }
            Do::Tag(t) => {
                let _lock = self.lib.lock()?;
                self.lib.assign(&self.items[self.selected], &t)?;
                self.menu = Some(Menu::Tag);
            }
            Do::AddTag => {
                let tag = self.tag.read(cx).value().trim().to_string();
                valid(&tag)?;
                if self.settings {
                    self.lib.config.tags.insert(tag);
                    self.persist()?;
                } else {
                    let _lock = self.lib.lock()?;
                    let item = &self.items[self.selected];
                    // Assigning toggles, and adding a tag twice must not remove it.
                    if !self.lib.tags(item).contains(&tag) {
                        self.lib.assign(item, &tag)?;
                    }
                    self.menu = Some(Menu::Tag);
                }
                self.tag.update(cx, |s, c| {
                    s.set_value("", w, c);
                    s.focus(w, c)
                });
            }
            Do::Provider(p) => {
                let ignored = &mut self.lib.config.ignored;
                if !ignored.remove(&p) {
                    ignored.insert(p);
                }
                self.filter = None;
                self.persist()?;
                self.reload(w, cx)?;
            }
            Do::SyncTag(t) => {
                let selected = &mut self.lib.config.selected;
                if !selected.remove(&t) {
                    selected.insert(t);
                }
                self.persist()?;
                if !self.lib.config.repo.is_empty() {
                    self.job(None, true, None, w, cx);
                }
            }
            Do::Links(provider) => {
                let mut targets = self.lib.link_targets();
                if !targets.remove(&provider) {
                    targets.insert(provider);
                }
                self.lib.config.link_targets = Some(targets);
                self.persist()?;
            }
            Do::Configure => {
                ensure!(
                    self.repo_state != RepoState::Checking,
                    "Still checking GitHub. Try again in a moment."
                );
                if matches!(
                    self.repo_state,
                    RepoState::Found(Remote::Missing | Remote::Empty)
                ) {
                    self.create_repo(w, cx)?;
                } else {
                    self.configure(cx)?;
                    self.saved_notice();
                    self.job(None, true, None, w, cx);
                }
            }
            Do::Timer(enable) => {
                let minutes = if enable {
                    self.configure(cx)?;
                    Some(self.minutes.read(cx).value().trim().parse()?)
                } else {
                    None
                };
                self.job(Some(minutes), false, None, w, cx);
            }
            Do::Sync(preview, choice) => {
                if self.settings {
                    self.configure(cx)?;
                }
                self.job(None, preview, choice, w, cx);
            }
            Do::Reload => {
                self.lib = Library::open()?;
                self.repo
                    .update(cx, |v, c| v.set_value(self.lib.config.repo.clone(), w, c));
                self.directory.update(cx, |v, c| {
                    v.set_value(folder(&self.lib.config).to_owned(), w, c)
                });
                self.reload(w, cx)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn saved_notice(&mut self) {
        self.notice = if self.lib.config.selected.is_empty() {
            "Repository connected. Now choose the tags to sync below.".into()
        } else {
            "Repository saved".into()
        };
    }
    fn create_repo(&mut self, w: &mut Window, cx: &mut Cx) -> Result<()> {
        let repo = sync::parse_repo(&self.repo.read(cx).value())?;
        self.busy = true;
        let created = repo.clone();
        let task = cx
            .background_executor()
            .spawn(async move { sync::prepare(&repo) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.busy = false;
                let saved = result.and_then(|_| {
                    v.repo_state = RepoState::Unknown;
                    // The field may have been edited while GitHub was working.
                    v.repo.update(cx, |s, c| s.set_value(created, w, c));
                    v.configure(cx)
                });
                match saved {
                    Ok(()) => v.saved_notice(),
                    Err(e) => v.fail(e),
                }
                v.check_repo(Duration::ZERO, w, cx);
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    fn configure(&mut self, cx: &App) -> Result<()> {
        ensure!(
            self.repo_state != RepoState::Found(Remote::Missing),
            "This repository does not exist yet. Create it first."
        );
        let mut copy = self.lib.clone();
        crate::configure(
            &mut copy,
            self.repo.read(cx).value().trim().into(),
            self.directory.read(cx).value().trim().into(),
        )?;
        let _lock = copy.lock()?;
        copy.persist()?;
        self.lib = copy;
        Ok(())
    }
    fn job(
        &mut self,
        timer: Option<Option<u32>>,
        preview: bool,
        choice: Option<(Names, bool)>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.busy = true;
        let mut lib = self.lib.clone();
        let task = cx.background_executor().spawn(async move {
            let result = if let Some(minutes) = timer {
                schedule::set(&mut lib, minutes).map(|_| None)
            } else {
                sync::sync(&mut lib, preview, choice, false).map(Some)
            };
            (lib, result)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (lib, result) = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.busy = false;
                v.lib = lib;
                match result {
                    Err(e) => v.fail(e),
                    Ok(Some(report)) => {
                        v.notice = if preview {
                            format!("Preview · {}", report.summary())
                        } else {
                            report.summary()
                        };
                        if !report.issues.is_empty() {
                            v.settings = true;
                        }
                        v.report = report;
                        if preview {
                            if let Err(e) = v.persist() {
                                v.fail(e)
                            }
                        } else if !v.dirty(cx)
                            && let Err(e) = v.reload(w, cx)
                        {
                            v.fail(e)
                        }
                    }
                    Ok(None) => v.notice = "Schedule updated".into(),
                }
                cx.notify();
            });
        })
        .detach()
    }
}
impl Workspace {
    fn sidebar(&self, cx: &Cx) -> Div {
        let mut list = col()
            .id("items")
            .flex_1()
            .min_h_0()
            .px_3()
            .gap_1()
            .overflow_y_scroll();
        let rows = self.visible(cx);
        let count = rows.len();
        let current = (self.selected < self.items.len()).then(|| self.lead(self.selected));
        for n in rows {
            let item = &self.items[n];
            let group = self.group(n);
            let assigned: Names = group
                .iter()
                .flat_map(|c| self.lib.tags(&self.items[*c]))
                .collect();
            let selected = current == Some(n) && !self.settings;
            let title = if !item.prompt {
                item.name.clone()
            } else if !item.path.exists() {
                format!("{} · no prompt yet", item.routes[0].provider)
            } else if item.routes.len() > 1 {
                "Global prompt".into()
            } else {
                format!("{} prompt", item.routes[0].provider)
            };
            let enabled = !item.off() && (!item.prompt || item.path.exists());
            // A skill everywhere is the normal case, so only exceptions are shown.
            let (lead, marks) = if item.prompt {
                let users = PROVIDERS.into_iter().filter(|p| self.active(n, p));
                ("Used by", users.collect())
            } else if enabled {
                ("Not in", self.missing(n))
            } else {
                ("Turned off", vec![])
            };
            let line = row()
                .id(("item", n))
                .cursor_pointer()
                .flex_shrink_0()
                .rounded_lg()
                .px_3()
                .py(px(6.))
                .min_h(px(46.))
                .border_1()
                .border_color(rgb(if selected { 0x525c6a } else { PANEL }))
                .when(selected, |d| d.bg(rgb(RAISED)))
                .when(!selected, |d| d.hover(|h| h.bg(rgb(0x2e343d))))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(if selected {
                                    ACCENT
                                } else if enabled {
                                    INK
                                } else {
                                    DIM
                                }))
                                .child(title),
                        )
                        .when(!marks.is_empty() || !enabled && !item.prompt, |d| {
                            d.child(
                                row()
                                    .flex_wrap()
                                    .gap_x_2()
                                    .gap_y_1()
                                    .child(hint(lead).text_size(px(11.)))
                                    .children(marks.into_iter().map(|p| mark(p, true))),
                            )
                        })
                        .when(group.len() > 1, |d| {
                            d.child(
                                hint(format!("{} separate copies", group.len()))
                                    .text_size(px(11.))
                                    .text_color(rgb(WARN)),
                            )
                        }),
                )
                .when(!item.prompt, |d| {
                    d.child(
                        row()
                            .w(px(TAGS))
                            .flex_shrink_0()
                            .flex_wrap()
                            .gap_1()
                            .children(assigned.iter().map(|t| {
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .rounded_sm()
                                    .px(px(6.))
                                    .bg(rgb(if selected { HOVER } else { RAISED }))
                                    .text_size(px(11.))
                                    .text_color(rgb(ACCENT))
                                    .child(t.clone())
                            })),
                    )
                    .child(
                        row()
                            .id(("toggle", n))
                            .py_2()
                            .cursor_pointer()
                            .child(switch(enabled))
                            .tooltip(tip(if enabled {
                                "Turn this skill off everywhere on this computer"
                            } else {
                                "Turn this skill on"
                            }))
                            .on_click(cx.listener(move |v, _: &ClickEvent, w, c| {
                                c.stop_propagation();
                                v.act(Do::Toggle(n), w, c)
                            })),
                    )
                })
                .on_click(cx.listener(move |v, _: &ClickEvent, w, c| v.act(Do::Select(n), w, c)));
            list = list.child(line);
        }
        if count == 0 {
            list = list.child(hint("No matching files").p_4());
        }
        let same = self.same_skills();
        col()
            .h_full()
            .w(px(SIDE))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .px_5()
                    .h(px(72.))
                    .flex_shrink_0()
                    .child(
                        svg()
                            .data(include_bytes!("../assets/mark.svg"))
                            .size(px(30.))
                            .text_color(rgb(ACCENT)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(21.))
                            .child("Ostrata"),
                    )
                    .child(spacer())
                    .child(
                        button("settings", "Settings", "settings", Do::Settings, cx)
                            .tooltip(tip("Harnesses, GitHub repository, tags and schedule"))
                            .text_color(rgb(if self.settings { ACCENT } else { DIM })),
                    ),
            )
            .child(
                row()
                    .mx_4()
                    .mb_4()
                    .bg(rgb(BASE))
                    .rounded_lg()
                    .p_1()
                    .gap_1()
                    .children(
                        [(false, "Skills", "layers"), (true, "Prompts", "file-text")]
                            .into_iter()
                            .map(|(p, s, icon)| {
                                button(s, s, icon, Do::Page(p), cx)
                                    .flex_1()
                                    .when(p == self.prompts, |d| d.bg(rgb(RAISED)))
                                    .when(p != self.prompts, |d| d.text_color(rgb(DIM)))
                            }),
                    ),
            )
            .child(
                div().mx_4().child(
                    Input::new(&self.search)
                        .prefix(glyph("search").text_color(rgb(DIM)))
                        .cleanable(true),
                ),
            )
            .child(
                row()
                    .mx_3()
                    .py_2()
                    .child(
                        button(
                            "filter",
                            match &self.filter {
                                None => "All harnesses".into(),
                                Some((p, true)) => format!("Not in {p}"),
                                Some((p, false)) => format!("In {p}"),
                            },
                            "chevron-down",
                            Do::Menu(Menu::Filter),
                            cx,
                        )
                        .tooltip(tip("Show only what one harness uses or lacks"))
                        .text_color(rgb(self.filter.as_ref().map_or(DIM, |(p, _)| tone(p)))),
                    )
                    .child(spacer())
                    .when(!self.prompts, |d| {
                        d.child(
                            button("new", "New", "plus", Do::Menu(Menu::New), cx)
                                .tooltip(tip(format!("Create a skill in {}", self.lib.main())))
                                .text_color(rgb(ACCENT)),
                        )
                    }),
            )
            .when(!same.is_empty() && !self.prompts, |d| {
                d.child(
                    col()
                        .mx_4()
                        .mb_2()
                        .p_3()
                        .gap_2()
                        .rounded_lg()
                        .bg(rgb(0x36352f))
                        .child(hint(match same.len() {
                            1 => "1 skill has identical copies".to_owned(),
                            n => format!("{n} skills have identical copies"),
                        }))
                        .child(
                            button("merge-same", "Link them", "link", Do::MergeSame, cx)
                                .bg(rgb(RAISED))
                                .text_color(rgb(WARN))
                                .tooltip(tip(format!(
                                    "Keep one copy of each, in {} where possible, and replace the rest with links. Replaced copies are backed up. Affects: {}",
                                    self.lib.main(),
                                    same.join(", ")
                                ))),
                        ),
                )
            })
            .when(count > 0 && !self.prompts, |d| {
                let label = |s: &str| hint(s).text_size(px(11.)).text_color(rgb(DIM));
                // Matches the padding, border and switch of the rows below.
                d.child(
                    row()
                        .flex_shrink_0()
                        .px(px(25.))
                        .pb_1()
                        .child(label("Skill").flex_1())
                        .child(label("Tags").w(px(TAGS)))
                        .child(div().w(px(32.))),
                )
            })
            .child(list)
            .child(self.sync_bar(cx))
    }
    fn sync_bar(&self, cx: &Cx) -> Div {
        let cfg = &self.lib.config;
        let (status, control) = if cfg.repo.is_empty() {
            (
                "Not connected".into(),
                button("sync", "Set up", "settings", Do::OpenSettings, cx)
                    .tooltip(tip("Open Settings to choose or create a GitHub repository")),
            )
        } else if cfg.selected.is_empty() {
            (
                "No tags selected".into(),
                button("sync", "Choose tags", "settings", Do::OpenSettings, cx)
                    .tooltip(tip("Open Settings to choose which tags to sync")),
            )
        } else {
            (
                if cfg.scheduled {
                    period(cfg.interval)
                } else {
                    "Manual only".into()
                },
                button("sync", "Sync now", "refresh-cw", Do::Sync(false, None), cx)
                    .tooltip(tip(format!("Send and receive changes with {}", cfg.repo))),
            )
        };
        row()
            .p_4()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .child(dot(if cfg.scheduled { MINT } else { FAINT }))
                            .child("GitHub sync"),
                    )
                    .child(hint(status).truncate()),
            )
            .child(control.bg(rgb(RAISED)))
    }
    /// Offer to turn separate copies into one file with links.
    fn copies_card(&self, cx: &Cx) -> Option<Div> {
        let item = self.items.get(self.selected)?;
        let card = || {
            col()
                .p_4()
                .gap_3()
                .rounded_lg()
                .border_1()
                .border_color(rgb(0x5f5a45))
                .bg(rgb(0x33332f))
        };
        if item.prompt && !item.path.exists() {
            let p = item.routes[0].provider.clone();
            let n = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| i.prompt && i.path.exists())
                .max_by_key(|(_, i)| {
                    (
                        self.lib.place(i, self.lib.main()) == Place::Main,
                        i.routes.len(),
                    )
                })?
                .0;
            let from = self.items[n].routes[0].provider.clone();
            return Some(
                card()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(format!(
                        "{p} has no global prompt. Share the one {from} uses?"
                    )))
                    .child(
                        primary("adopt", "Use the same prompt", Do::Adopt(n, p.clone()), cx)
                            .tooltip(tip(format!(
                                "Link {p} to the {from} prompt, so you edit one file for both"
                            ))),
                    ),
            );
        }
        let same = *self.duplicates.get(key(item))?;
        let all = copies(&self.items, item);
        let lead = self.lib.lead(&self.items, item)?;
        let mut card = card()
            .child(
                row()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if item.prompt {
                                format!("{} separate global prompts", all.len())
                            } else {
                                format!("{} separate copies", all.len())
                            }),
                    )
                    .child(badge(
                        if same { "Identical" } else { "Different" },
                        if same { MINT } else { WARN },
                    )),
            )
            .child(hint(
                "Pick the main one. The others become links to it, so you only edit one file. Replaced copies are backed up.",
            ));
        for n in all {
            let copy = &self.items[n];
            let here = n == self.selected;
            let edited = copy
                .path
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| {
                    chrono::DateTime::<chrono::Local>::from(t)
                        .format("%b %d, %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let mut owners = Names::new();
            card = card.child(
                row()
                    .gap_3()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                row().flex_wrap().gap_x_2().children(
                                    copy.routes
                                        .iter()
                                        .filter(|r| owners.insert(r.provider.clone()))
                                        .map(|r| mark(&r.provider, !copy.off())),
                                ),
                            )
                            .child(
                                hint(format!("{} · {edited}", self.tilde(copy.source())))
                                    .truncate(),
                            ),
                    )
                    .when(!here && !same, |d| {
                        d.child(
                            button(
                                format!("compare-{n}"),
                                if self.diff.as_ref().is_some_and(|(d, _)| *d == n) {
                                    "Hide changes"
                                } else {
                                    "Compare"
                                },
                                "",
                                Do::Compare(n),
                                cx,
                            )
                            .tooltip(tip("Show how this copy differs from the one shown below")),
                        )
                    })
                    .child(if here {
                        hint("Shown below").px_2()
                    } else {
                        div().child(
                            button(format!("view-{n}"), "View", "eye", Do::Select(n), cx)
                                .tooltip(tip("Open this copy in the editor below")),
                        )
                    })
                    .child(
                        button(
                            format!("keep-{n}"),
                            "Keep this one",
                            if n == lead { "star" } else { "" },
                            Do::Keep(n),
                            cx,
                        )
                        .bg(rgb(RAISED))
                        .when(n == lead, |d| d.text_color(rgb(ACCENT)))
                        .tooltip(tip(
                            "Make this the main copy and replace the others with links to it",
                        )),
                    ),
            );
        }
        if let Some((_, text)) = &self.diff {
            let mut lines = col()
                .id("diff")
                .max_h(px(190.))
                .overflow_y_scroll()
                .p_2()
                .rounded_md()
                .bg(rgb(PANEL))
                .text_size(px(12.));
            for line in text.lines().take(400) {
                lines = lines.child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(match line.as_bytes().first() {
                            Some(b'+') => MINT,
                            Some(b'-') => ERROR,
                            _ => DIM,
                        }))
                        .child(line.to_owned()),
                );
            }
            card = card.child(lines);
        }
        Some(card)
    }
    /// Clickable harness chips: one click turns the item on or off there.
    fn chips(&self, item: &Item, cx: &Cx) -> Div {
        let mut chips = row().flex_wrap().gap_2();
        if item.prompt && !item.path.exists() {
            return chips;
        }
        for p in PROVIDERS
            .into_iter()
            .filter(|p| self.lib.shown(p) && (!item.prompt || *p != "Agents"))
        {
            let place = self.lib.place(item, p);
            let mode = item
                .routes
                .iter()
                .find(|r| r.provider == p)
                .map_or("Off", |r| r.mode.as_str());
            let on = matches!(place, Place::Main | Place::Linked | Place::Inherited)
                && !item.off()
                && mode != "Disabled";
            let (icon, text) = match place {
                Place::Main if item.off() => ("star", "Click to turn the skill back on".into()),
                Place::Linked if item.off() => ("link", "Click to turn the skill back on".into()),
                Place::Main => (
                    "star",
                    format!(
                        "Main copy: the real files are here. Click to turn off for {p}. If other harnesses link to it, the files move to one of them"
                    ),
                ),
                Place::Linked => (
                    "link",
                    format!("Linked to the main copy. Click to turn off for {p}"),
                ),
                Place::Inherited => (
                    "folder",
                    format!(
                        "{p} reads this from {}. Turn it off there",
                        item.routes
                            .iter()
                            .find(|r| r.provider == p)
                            .map(|r| self.tilde(&r.path))
                            .unwrap_or_default()
                    ),
                ),
                Place::Separate => (
                    "copy",
                    format!("{p} has its own separate copy. Click to view it"),
                ),
                Place::Broken => (
                    "triangle-alert",
                    format!("The link in {p} is broken. Click to repair it"),
                ),
                Place::Absent => ("", format!("Not used by {p}. Click to turn on with a link")),
            };
            let label = match place {
                Place::Separate => "Own copy",
                Place::Broken => "Broken link",
                _ if mode == "Disabled" => "Disabled in config",
                _ if !on => "Off",
                _ => match mode {
                    "Global" | "Auto" | "Shared" | "Unknown" => "On",
                    other => other,
                },
            };
            chips = chips.child(
                row()
                    .id(format!("chip-{p}"))
                    .cursor_pointer()
                    .rounded_md()
                    .border_1()
                    .border_color(if on {
                        rgba((tone(p) << 8) | 0x88)
                    } else {
                        rgb(LINE)
                    })
                    .when(on, |d| d.bg(rgba((tone(p) << 8) | 0x1c)))
                    .hover(|d| d.bg(rgb(HOVER)))
                    .px_2()
                    .h(px(29.))
                    .text_size(px(12.))
                    .text_color(rgb(if on { tone(p) } else { DIM }))
                    .child(dot(if on { tone(p) } else { FAINT }))
                    .child(p)
                    .when(!icon.is_empty(), |d| {
                        d.child(glyph(icon).size(px(12.)).text_color(rgb(if on {
                            tone(p)
                        } else {
                            DIM
                        })))
                    })
                    .child(
                        hint(label).when(matches!(place, Place::Separate | Place::Broken), |d| {
                            d.text_color(rgb(WARN))
                        }),
                    )
                    .tooltip(tip(text))
                    .on_click(
                        cx.listener(move |v, _: &ClickEvent, w, c| {
                            v.act(Do::Place(p.into()), w, c)
                        }),
                    ),
            );
        }
        chips.child(
            button("places", "Manage", "settings-2", Do::Menu(Menu::Places), cx)
                .text_color(rgb(ACCENT))
                .tooltip(tip(
                    "Choose which harness holds the main copy and replace separate copies",
                )),
        )
    }
    /// The title. Clicking a skill's name turns it into a field.
    fn heading(&self, item: &Item, cx: &Cx) -> Stateful<Div> {
        let title = row()
            .id("title")
            .h(px(40.))
            .min_w_0()
            .text_size(px(27.))
            .font_weight(FontWeight::SEMIBOLD);
        if item.prompt {
            return title.child(if item.routes.len() > 1 {
                "Global prompt".into()
            } else {
                format!("{} prompt", item.routes[0].provider)
            });
        }
        if self.renaming {
            return title
                .text_size(px(14.))
                .child(
                    div()
                        .w(px(300.))
                        .flex_shrink(1.)
                        .child(Input::new(&self.title)),
                )
                .child(primary("rename", "Rename", Do::Rename, cx).tooltip(tip(
                    "Rename the folder, its links and the name in SKILL.md (Enter)",
                )))
                .child(
                    button("cancel-rename", "", "x", Do::Close, cx).tooltip(tip("Cancel (Esc)")),
                );
        }
        title
            .cursor_text()
            .rounded_md()
            .mx(px(-8.))
            .px_2()
            .hover(|d| d.bg(rgb(RAISED)))
            .child(div().truncate().child(item.name.clone()))
            .tooltip(tip("Click to rename"))
            .on_click(cx.listener(|v, _: &ClickEvent, w, c| v.act(Do::StartRename, w, c)))
    }
    fn document(&self, cx: &Cx) -> Div {
        let Some(item) = self.items.get(self.selected) else {
            return col()
                .size_full()
                .justify_center()
                .items_center()
                .gap_4()
                .child(glyph("layers").size(px(40.)).text_color(rgb(ACCENT)))
                .child("Your workspace is empty")
                .child(primary("empty-new", "New skill", Do::Menu(Menu::New), cx))
                .child(button(
                    "empty-settings",
                    "Settings & sync",
                    "settings",
                    Do::Settings,
                    cx,
                ));
        };
        let tags = self.lib.tags(item);
        let dirty = self.dirty(cx);
        let path = self.tilde(&item.path);
        col()
            .size_full()
            .child(
                row()
                    .px_6()
                    .h(px(63.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(glyph("folder").text_color(rgb(DIM)))
                    .child(hint(path).flex_1().truncate())
                    .child(
                        button("reload", "", "refresh-cw", Do::Reload, cx)
                            .tooltip(tip("Reload files from disk"))
                            .text_color(rgb(DIM)),
                    )
                    .when(dirty, |d| {
                        d.child(
                            button("discard", "Discard", "", Do::Discard, cx)
                                .tooltip(tip("Drop unsaved changes")),
                        )
                    })
                    .child(
                        primary("save", "Save", Do::Save, cx)
                            .tooltip(tip(
                                "Save this file (Ctrl+S). Linked harnesses see it at once",
                            ))
                            .when(!dirty && item.path.exists(), |d| {
                                d.bg(rgb(RAISED)).text_color(rgb(DIM))
                            }),
                    ),
            )
            .child(
                col()
                    .px_6()
                    .py_5()
                    .gap_3()
                    .flex_shrink_0()
                    .child(row().child(self.heading(item, cx)).child(spacer()).when(
                        !item.prompt,
                        |d| {
                            d.child(
                                button(
                                    "tag",
                                    if tags.is_empty() {
                                        "Add tag".into()
                                    } else {
                                        tags.into_iter().collect::<Vec<_>>().join(", ")
                                    },
                                    "tag",
                                    Do::Menu(Menu::Tag),
                                    cx,
                                )
                                .tooltip(tip("Tags decide which skills sync to which computers"))
                                .bg(rgb(RAISED))
                                .text_color(rgb(ACCENT)),
                            )
                        },
                    ))
                    .when(!item.description.is_empty(), |d| {
                        d.child(
                            hint(
                                item.description
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            )
                            .text_size(px(13.))
                            .truncate(),
                        )
                    })
                    .child(self.chips(item, cx))
                    .children(self.copies_card(cx)),
            )
            .child(
                col()
                    .mx_6()
                    .flex_1()
                    .min_h_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(SURFACE))
                    .overflow_hidden()
                    .child(
                        row()
                            .px_4()
                            .h(px(42.))
                            .flex_shrink_0()
                            .bg(rgb(BASE))
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(glyph("file-text").text_color(rgb(ACCENT)))
                            .child(if item.prompt {
                                item.name.clone()
                            } else {
                                SKILL.into()
                            })
                            .child(spacer())
                            .child(hint(if dirty {
                                "Unsaved changes"
                            } else if item.off() {
                                "Disabled on this machine"
                            } else if !item.path.exists() {
                                "New file"
                            } else {
                                "Saved"
                            })),
                    )
                    .child(
                        div().size_full().flex_1().min_h_0().pt_2().child(
                            Editor::new(&self.editor)
                                .h(relative(1.))
                                .appearance(false)
                                .bordered(false)
                                .readonly(self.busy),
                        ),
                    ),
            )
            .child(
                row()
                    .px_6()
                    .h(px(40.))
                    .flex_shrink_0()
                    .child(hint(format!(
                        "{} lines",
                        self.editor.read(cx).value().lines().count()
                    )))
                    .child(spacer())
                    .child(hint("Markdown    ·    UTF-8")),
            )
    }
    fn preferences(&self, cx: &Cx) -> Stateful<Div> {
        let cfg = &self.lib.config;
        let block = || {
            col()
                .gap_3()
                .py_5()
                .border_b_1()
                .border_color(rgb(LINE))
                .flex_shrink_0()
        };
        let head = |text: &str| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(16.))
                .child(text.to_owned())
        };
        let mut providers = row().flex_wrap();
        let mut mains = row().flex_wrap();
        for p in PROVIDERS {
            let on = self.lib.shown(p);
            providers = providers.child(
                button(
                    format!("provider-{p}"),
                    p,
                    if on { "check" } else { "" },
                    Do::Provider(p.into()),
                    cx,
                )
                .bg(rgb(RAISED))
                .text_color(rgb(if on { tone(p) } else { DIM }))
                .tooltip(tip(if on {
                    format!("Hide {p} from the library. Its files stay untouched")
                } else {
                    format!("Show {p} in the library")
                })),
            );
            if on {
                let main = self.lib.main() == p;
                mains = mains.child(
                    button(
                        format!("main-{p}"),
                        p,
                        if main { "star" } else { "" },
                        Do::Primary(p.into()),
                        cx,
                    )
                    .bg(rgb(RAISED))
                    .when(main, |d| d.border_1().border_color(rgb(tone(p))))
                    .text_color(rgb(if main { tone(p) } else { DIM }))
                    .tooltip(tip(format!(
                        "Keep real files in {}",
                        self.tilde(&self.lib.roots[p].join("skills"))
                    ))),
                );
            }
        }
        let mut tags = row().flex_wrap();
        for tag in &cfg.tags {
            let on = cfg.selected.contains(tag);
            tags = tags.child(
                button(
                    format!("sync-{tag}"),
                    tag,
                    if on { "check" } else { "tag" },
                    Do::SyncTag(tag.clone()),
                    cx,
                )
                .bg(rgb(RAISED))
                .text_color(rgb(if on { ACCENT } else { DIM }))
                .tooltip(tip(if on {
                    "Synced with this computer. Click to stop syncing this tag here"
                } else {
                    "Not synced. Click to sync this tag with this computer"
                })),
            );
        }
        let m = self
            .minutes
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .unwrap_or(0);
        let typed = self.repo.read(cx).value().trim().to_owned();
        let changed = sync::parse_repo(&typed).unwrap_or(typed) != cfg.repo
            || sync::parse_directory(&self.directory.read(cx).value()) != cfg.directory;
        let (label, ready, color, status) = match &self.repo_state {
            RepoState::Unknown => (
                "Save",
                false,
                DIM,
                "Type owner/repository or paste a GitHub link.".into(),
            ),
            RepoState::Checking => ("Checking…", false, DIM, "Looking on GitHub…".into()),
            RepoState::Invalid(e) => ("Save", false, WARN, e.clone()),
            RepoState::Found(Remote::Missing) => (
                "Create private repo",
                true,
                WARN,
                "Not found with your GitHub account. You can create it now.".into(),
            ),
            RepoState::Found(Remote::Empty) => (
                "Initialize and save",
                true,
                WARN,
                "This repository is empty. It needs a first commit before syncing.".into(),
            ),
            RepoState::Found(Remote::Ready { private, writable }) => (
                if changed { "Save" } else { "Saved" },
                changed,
                if *writable { MINT } else { WARN },
                format!(
                    "Found {} repository{}",
                    if *private { "private" } else { "public" },
                    if *writable {
                        "."
                    } else {
                        ", but you cannot write to it. Uploads will fail."
                    }
                ),
            ),
            RepoState::Failed(e) => ("Save", changed, ERROR, format!("Could not check: {e}")),
        };
        let repository = row()
            .items_end()
            .child(
                col()
                    .flex_1()
                    .gap_1()
                    .child(hint("Repository"))
                    .child(Input::new(&self.repo)),
            )
            .child(
                col()
                    .w(px(160.))
                    .gap_1()
                    .child(hint("Folder inside it"))
                    .child(Input::new(&self.directory)),
            )
            .child(if ready {
                primary("configure", label, Do::Configure, cx).tooltip(tip(match label {
                    "Save" => "Use this repository for sync",
                    "Initialize and save" => {
                        "Add a README as the first commit, then use this repository"
                    }
                    _ => "Create it on GitHub with your gh account, then use it for sync",
                }))
            } else {
                row()
                    .id("configure")
                    .h(px(32.))
                    .px_4()
                    .rounded_md()
                    .bg(rgb(RAISED))
                    .text_size(px(13.))
                    .text_color(rgb(DIM))
                    .child(label)
            });
        let layout = hint(format!(
            "Each skill is stored once as {}<skill>. Tags are listed in {} next to them.",
            match sync::parse_directory(&self.directory.read(cx).value()) {
                d if d.is_empty() => d,
                d => format!("{d}/"),
            },
            sync::MANIFEST
        ));
        let status = row()
            .child(dot(color))
            .child(hint(status).flex_1().min_w_0());
        let targets = self.lib.link_targets();
        let mut link_buttons = row().flex_wrap().child(hint("Auto-link to"));
        for provider in PROVIDERS.into_iter().filter(|p| self.lib.shown(p)) {
            let enabled = targets.contains(provider);
            link_buttons = link_buttons.child(
                button(
                    format!("links-{provider}"),
                    provider,
                    if enabled { "check" } else { "plus" },
                    Do::Links(provider.into()),
                    cx,
                )
                .text_color(rgb(if enabled { MINT } else { DIM }))
                .tooltip(tip(
                    "Create missing links during sync. Existing folders and links stay in place.",
                )),
            );
        }
        let commands = row()
            .flex_wrap()
            .child(spacer())
            .child(
                button("preview", "Preview", "search", Do::Sync(true, None), cx).tooltip(tip(
                    "List what a sync would change, without changing anything",
                )),
            )
            .child(
                primary(
                    "run",
                    if self.report.onboarding.is_some() {
                        "Connect"
                    } else {
                        "Sync now"
                    },
                    Do::Sync(false, None),
                    cx,
                )
                .tooltip(tip("Send and receive changes for the selected tags")),
            );
        let add_tag = row()
            .child(div().w(px(240.)).child(Input::new(&self.tag)))
            .child(button("add-tag", "Create tag", "plus", Do::AddTag, cx).bg(rgb(RAISED)));
        let frequency = row()
            .flex_wrap()
            .child(glyph("clock"))
            .child("Every")
            .child(div().w(px(86.)).child(Input::new(&self.minutes)))
            .child("minutes")
            .child(hint(if (5..=1440).contains(&m) {
                period(m)
            } else {
                "5–1440 minutes".into()
            }))
            .child(spacer())
            .when(cfg.scheduled, |d| {
                d.child(
                    button("stop", "Turn off", "", Do::Timer(false), cx)
                        .tooltip(tip("Stop syncing in the background")),
                )
            })
            .child(primary(
                "start",
                if cfg.scheduled { "Update" } else { "Enable" },
                Do::Timer(true),
                cx,
            ));
        let timer = row().child(head("Background sync")).child(badge(
            if cfg.scheduled {
                period(cfg.interval)
            } else {
                "Off".into()
            },
            if cfg.scheduled { MINT } else { DIM },
        ));
        let mut page=col().id("prefs").size_full().overflow_y_scroll().px_8().py_5()
            .child(row().child(div().text_size(px(25.)).font_weight(FontWeight::SEMIBOLD).child("Settings")).child(spacer()).child(button("done","Done","check",Do::Settings,cx)))
            .child(block().child(head("Visible harnesses")).child(hint("Choose which harnesses appear in the library.")).child(providers))
            .child(block().child(head("Main harness")).child(hint("Real files live here and other harnesses link to them. Applies to new, downloaded and merged skills. To move an existing one, open it and use Manage.")).child(mains))
            .child(block().child(head("GitHub repository")).child(repository).child(layout).child(status).child(link_buttons).child(commands))
            .child(block().child(head("Tags to sync")).child(hint("Skills with a checked tag sync with this computer. Preview finds tags already in your repository.")).child(tags).child(add_tag))
            .child(block().child(timer).child(hint("Runs while Ostrata is closed. Notifications appear only when files or links change.")).child(frequency))
            .when(!self.report.time.is_empty(),|d|d.child(block().child(head(&format!("Sync report   ·   {}",self.report.time))).child(hint(self.report.summary()))));
        if !changed && !self.report.conflicts.is_empty() {
            let keys: Names = self
                .report
                .conflicts
                .iter()
                .map(|c| c.key.clone())
                .collect();
            page = page.child(block().child(head("Review differences"))
                .child(hint("Choose a version for each skill below, or sync all listed conflicts at once. Replaced local folders are saved in ~/.ostrata/backups."))
                .child(row().child(button("all-remote","Prefer GitHub","",Do::Sync(false,Some((keys.clone(),false))),cx).bg(rgb(RAISED)))
                .child(button("all-local","Prefer local","",Do::Sync(false,Some((keys,true))),cx).bg(rgb(RAISED)))));
        }
        for c in self.report.conflicts.iter().filter(|_| !changed) {
            page = page.child(
                block()
                    .child(head(&c.name))
                    .child(div().text_size(px(12.)).child(c.diff.clone()))
                    .child(
                        row()
                            .child(
                                button(
                                    format!("local-{}", c.name),
                                    "Keep local",
                                    "",
                                    Do::Sync(false, Some((Names::from([c.key.clone()]), true))),
                                    cx,
                                )
                                .tooltip(tip("Overwrite the GitHub version with this computer's"))
                                .bg(rgb(RAISED)),
                            )
                            .child(
                                button(
                                    format!("remote-{}", c.name),
                                    "Keep GitHub",
                                    "",
                                    Do::Sync(false, Some((Names::from([c.key.clone()]), false))),
                                    cx,
                                )
                                .tooltip(tip("Overwrite this computer's version with GitHub's"))
                                .bg(rgb(RAISED)),
                            ),
                    ),
            );
        }
        page
    }
    fn dropdown(&self, m: Menu, cx: &Cx) -> Div {
        let mut panel = col()
            .id("dropdown")
            .absolute()
            .w(px(278.))
            .max_h(px(420.))
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .rounded_lg()
            .shadow_lg()
            .bg(rgb(0x343b45))
            .border_1()
            .border_color(rgb(0x4d5663))
            .occlude();
        match m {
            Menu::Filter => {
                panel = panel.top(px(196.)).left(px(14.)).child(
                    button("all", "All harnesses", "", Do::Filter(None), cx).justify_start(),
                );
                for missing in [true, false] {
                    for p in PROVIDERS.into_iter().filter(|p| self.lib.shown(p)) {
                        let choice = Some((p.to_owned(), missing));
                        let label = format!("{} {p}", if missing { "Not in" } else { "In" });
                        panel = panel.child(
                            button(
                                label.clone(),
                                label,
                                if self.filter == choice { "check" } else { "" },
                                Do::Filter(choice),
                                cx,
                            )
                            .text_color(rgb(tone(p)))
                            .justify_start(),
                        )
                    }
                }
            }
            Menu::New => {
                panel = panel
                    .left(px(15.))
                    .top(px(196.))
                    .child(format!("Create a skill in {}", self.lib.main()))
                    .child(Input::new(&self.name))
                    .child(primary("create", "Create", Do::Create, cx))
            }
            Menu::Tag => {
                panel = panel.right(px(24.)).top(px(123.)).child(hint(
                    "Assign tags · removing the last tag takes the skill off GitHub at the next sync.",
                ));
                if let Some(i) = self.items.get(self.selected) {
                    let tags = self.lib.tags(i);
                    for t in &self.lib.config.tags {
                        panel = panel.child(
                            button(
                                format!("tag-{t}"),
                                t,
                                if tags.contains(t) { "check" } else { "tag" },
                                Do::Tag(t.clone()),
                                cx,
                            )
                            .justify_start()
                            .when(tags.contains(t), |d| d.text_color(rgb(ACCENT))),
                        );
                    }
                }
                panel = panel.child(
                    row()
                        .child(div().flex_1().child(Input::new(&self.tag)))
                        .child(button("create-tag", "Add", "plus", Do::AddTag, cx)),
                );
            }
            Menu::Places => {
                panel = panel
                    .w(px(420.))
                    .top(px(196.))
                    .left(px(SIDE + 24.))
                    .child("Where this lives")
                    .child(hint(
                        "One harness holds the real files (the main copy). The others link to it.",
                    ));
                if let Some(item) = self.items.get(self.selected) {
                    for p in PROVIDERS
                        .into_iter()
                        .filter(|p| self.lib.shown(p) && (!item.prompt || *p != "Agents"))
                    {
                        let place = self.lib.place(item, p);
                        let line = row()
                            .min_h(px(32.))
                            .child(dot(tone(p)))
                            .child(div().w(px(76.)).text_color(rgb(tone(p))).child(p))
                            .child(
                                hint(match place {
                                    Place::Main => "Main copy",
                                    Place::Linked => "Linked",
                                    Place::Inherited => "Reads another folder",
                                    Place::Separate => "Separate copy",
                                    Place::Broken => "Broken link",
                                    Place::Absent => "Off",
                                })
                                .flex_1(),
                            );
                        panel = panel.child(match place {
                            Place::Main => line.child(glyph("star").text_color(rgb(tone(p)))),
                            Place::Separate => line.child(
                                button(
                                    format!("replace-{p}"),
                                    "Replace with link",
                                    "link",
                                    Do::Replace(p.into()),
                                    cx,
                                )
                                .text_color(rgb(WARN))
                                .tooltip(tip(format!(
                                    "Remove the copy in {p} and link to the one you are viewing. The old copy is backed up"
                                ))),
                            ),
                            _ => line.child(
                                button(
                                    format!("make-main-{p}"),
                                    "Make main",
                                    "star",
                                    Do::MainPlace(p.into()),
                                    cx,
                                )
                                .tooltip(tip(format!(
                                    "Move the real files to {p} and leave a link where they were"
                                ))),
                            ),
                        });
                    }
                }
            }
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("outside")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, _, w, c| {
                            c.stop_propagation();
                            v.act(Do::Close, w, c)
                        }),
                    ),
            )
            .child(panel)
    }
}
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let mut main = col().relative().flex_1().min_w_0().h_full();
        if self.settings {
            main = main.child(self.preferences(cx))
        } else {
            main = main.child(self.document(cx))
        }
        if self.busy || !self.notice.is_empty() {
            main = main.child(
                row()
                    .id("notice")
                    .absolute()
                    .bottom(px(52.))
                    .left_6()
                    .right_6()
                    .occlude()
                    .rounded_lg()
                    .shadow_lg()
                    .border_1()
                    .border_color(rgb(0x5d5a58))
                    .px_5()
                    .py_2()
                    .bg(rgb(0x3b4049))
                    .text_color(rgb(if self.error { ERROR } else { ACCENT }))
                    .child(div().flex_1().min_w_0().child(if self.busy {
                        "Working…".into()
                    } else {
                        self.notice.clone()
                    }))
                    .child(button("dismiss", "", "x", Do::Close, cx).tooltip(tip("Dismiss"))),
            );
        }
        row()
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .gap_0()
            .bg(rgb(BASE))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .child(self.sidebar(cx))
            .child(main)
            .when_some(self.menu, |d, m| d.child(self.dropdown(m, cx)))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, c| {
                if e.keystroke.key == "escape" {
                    v.act(Do::Close, w, c);
                } else if e.keystroke.key == "s"
                    && (e.keystroke.modifiers.control || e.keystroke.modifiers.platform)
                    && !v.settings
                    && v.selected < v.items.len()
                {
                    v.act(Do::Save, w, c)
                }
            }))
    }
}
/// Match the editor, fields and tooltips to the slate palette.
fn slate(theme: &mut Theme) {
    let c = |hex: u32| Hsla::from(rgb(hex));
    theme.colors.background = c(BASE);
    theme.colors.foreground = c(INK);
    theme.colors.muted = c(RAISED);
    theme.colors.muted_foreground = c(DIM);
    theme.colors.border = c(LINE);
    theme.colors.input = c(0x4d5663);
    theme.colors.popover = c(0x3b434e);
    theme.colors.popover_foreground = c(INK);
    theme.colors.accent = c(RAISED);
    theme.colors.accent_foreground = c(INK);
    theme.colors.ring = c(0x7f8da1);
    theme.colors.caret = c(ACCENT);
    theme.colors.selection = c(0x4a5a70);
    let highlight = std::sync::Arc::make_mut(&mut theme.highlight_theme);
    let style = &mut highlight.style;
    style.editor_background = Some(c(SURFACE));
    style.editor_gutter_background = Some(c(SURFACE));
    style.editor_foreground = Some(c(INK));
    style.editor_active_line = Some(c(0x373f49));
    style.editor_line_number = Some(c(FAINT));
    style.editor_active_line_number = Some(c(DIM));
    let ink = |style: serde_json::Value| serde_json::from_value(style).ok();
    let syntax = &mut style.syntax;
    syntax.title = ink(serde_json::json!({"color": "#e8bd9a", "font_weight": 600}));
    syntax.link_text = ink(serde_json::json!({"color": "#9bb8ee"}));
    syntax.link_uri = ink(serde_json::json!({"color": "#8fa9cf", "font_style": "italic"}));
    for text in [
        &mut syntax.string,
        &mut syntax.text_literal,
        &mut syntax.text_code_span,
    ] {
        *text = ink(serde_json::json!({"color": "#aeceaa"}));
    }
}
pub fn launch(lib: Library) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::update(cx, slate);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1300.), px(820.)),
                    cx,
                ))),
                window_min_size: Some(size(px(1040.), px(640.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Ostrata".into()),
                    ..Default::default()
                }),
                app_id: Some("ostrata".into()),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, move |w, c| c.new(|cx| Workspace::new(lib, w, cx)))
                .detach_and_log_err(cx);
            cx.activate(true);
        });
}
