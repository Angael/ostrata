use crate::{
    library::*,
    schedule,
    sync::{self, Report},
};
use anyhow::{Result, ensure};
use gpui_kit::{
    component::{
        Theme, ThemeMode,
        input::{Editor, EditorState, Input, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};

const INK: u32 = 0xf2f1ee;
const DIM: u32 = 0x9a9da8;
const BASE: u32 = 0x151619;
const PANEL: u32 = 0x101114;
const LINE: u32 = 0x2a2c31;
const ACCENT: u32 = 0xffac78;
const MINT: u32 = 0x95d7bd;
const RAISED: u32 = 0x222429;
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
        .text_color(rgb(0xbabdc7))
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
fn dot(on: bool) -> Div {
    div()
        .size(px(7.))
        .rounded_full()
        .bg(rgb(if on { MINT } else { 0x656771 }))
}
fn switch(on: bool) -> Div {
    row()
        .w(px(32.))
        .h(px(18.))
        .px(px(3.))
        .rounded_full()
        .bg(rgb(if on { MINT } else { 0x484b54 }))
        .when(on, |d| d.justify_end())
        .child(
            div()
                .rounded_full()
                .size(px(12.))
                .bg(rgb(if on { 0x143529 } else { INK })),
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
    Link,
    Tag,
    Filter,
}
#[derive(Clone)]
enum Do {
    Page(bool),
    Settings,
    Select(usize),
    Toggle(usize),
    Menu(Menu),
    Close,
    Filter(String),
    Create,
    Link(String),
    Backup(String),
    Tag(String),
    AddTag,
    Provider(String),
    SyncTag(String),
    Links,
    Configure,
    Timer(bool),
    Sync(bool, Option<(String, bool)>),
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
    filter: String,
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
        .hover(|d| d.bg(rgb(0x32353b)))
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
        .text_color(rgb(0x291e18))
        .hover(|d| d.bg(rgb(0xffc096)))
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
            repo: field("owner/repository", &cfg.repo, w, cx),
            directory: field("Repository root", &cfg.directory, w, cx),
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
            filter: String::new(),
            original: String::new(),
            notice: String::new(),
            busy: false,
            error: false,
        };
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
        self.original = text;
        self.editor = editor(&self.original, w, cx);
        cx.observe(&self.editor, |_, _, cx| cx.notify()).detach();
        Ok(())
    }
    fn reload(&mut self, w: &mut Window, cx: &mut Cx) -> Result<()> {
        let prior = self.items.get(self.selected).cloned();
        self.items = self.lib.items()?;
        let n = self
            .items
            .iter()
            .position(|i| {
                i.prompt == self.prompts
                    && prior.as_ref().is_some_and(|p| {
                        if i.prompt {
                            p.routes[0].provider == i.routes[0].provider
                        } else {
                            p.folder() == i.folder()
                        }
                    })
            })
            .or_else(|| self.items.iter().position(|i| i.prompt == self.prompts))
            .unwrap_or(usize::MAX);
        self.load(n, w, cx)
    }
    fn act(&mut self, action: Do, w: &mut Window, cx: &mut Cx) {
        self.notice.clear();
        self.error = false;
        if let Err(e) = self.perform(action, w, cx) {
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
            return Ok(());
        }
        ensure!(!self.busy, "Sync in progress");
        if let Do::Menu(m) = a {
            self.menu = Some(m);
            return Ok(());
        }
        self.menu = None;
        if matches!(a, Do::Save) {
            let i = &self.items[self.selected];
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
            self.notice.clear();
            return Ok(());
        }
        if matches!(a, Do::Discard) {
            return self.reload(w, cx);
        }
        self.clean(cx)?;
        match a {
            Do::Settings => {
                self.settings = !self.settings;
                self.report = json(&self.lib.data.join("last.json")).unwrap_or_default();
            }
            Do::Page(p) => {
                self.settings = false;
                self.prompts = p;
                self.filter.clear();
                self.search.update(cx, |s, c| s.set_value("", w, c));
                self.reload(w, cx)?;
            }
            Do::Select(n) => {
                self.settings = false;
                self.load(n, w, cx)?;
            }
            Do::Toggle(n) => {
                let _lock = self.lib.lock()?;
                self.items[n].toggle()?;
                self.reload(w, cx)?;
            }
            Do::Filter(s) => {
                self.filter = s;
            }
            Do::Create => {
                let name = self.name.read(cx).value().trim().to_owned();
                let _lock = self.lib.lock()?;
                let provider = PROVIDERS
                    .into_iter()
                    .find(|p| self.lib.shown(p))
                    .ok_or_else(|| anyhow::anyhow!("Show a provider first"))?;
                let path = self.lib.create(&name, provider)?;
                self.settings = false;
                self.prompts = false;
                self.filter.clear();
                self.name.update(cx, |s, c| s.set_value("", w, c));
                self.search.update(cx, |s, c| s.set_value("", w, c));
                self.reload(w, cx)?;
                if let Some(n) = self.items.iter().position(|i| i.path == path) {
                    self.load(n, w, cx)?;
                }
            }
            Do::Backup(p) => {
                let _lock = self.lib.lock()?;
                let backup = self.lib.backup_prompt(&self.items[self.selected], &p)?;
                self.reload(w, cx)?;
                self.notice = format!("Original saved at {}", backup.display());
            }
            Do::Link(p) => {
                let _lock = self.lib.lock()?;
                self.lib.route(&self.items[self.selected], &p)?;
                self.reload(w, cx)?;
                self.menu = Some(Menu::Link);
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
                    self.lib.assign(&self.items[self.selected], &tag)?;
                    self.menu = Some(Menu::Tag);
                }
                self.tag.update(cx, |s, c| s.set_value("", w, c));
            }
            Do::Provider(p) => {
                let ignored = &mut self.lib.config.ignored;
                if !ignored.remove(&p) {
                    ignored.insert(p);
                }
                self.filter.clear();
                self.persist()?;
                self.reload(w, cx)?;
            }
            Do::SyncTag(t) => {
                let selected = &mut self.lib.config.selected;
                if !selected.remove(&t) {
                    selected.insert(t);
                }
                self.persist()?;
            }
            Do::Links => {
                self.lib.config.links = !self.lib.config.links;
                self.persist()?;
            }
            Do::Configure => {
                self.configure(cx)?;
                self.notice = "Repository saved".into();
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
                } else if self.lib.config.repo.is_empty() {
                    self.settings = true;
                    return Ok(());
                }
                self.job(None, preview, choice, w, cx);
            }
            Do::Reload => {
                self.lib = Library::open()?;
                self.repo
                    .update(cx, |v, c| v.set_value(self.lib.config.repo.clone(), w, c));
                self.directory.update(cx, |v, c| {
                    v.set_value(self.lib.config.directory.clone(), w, c)
                });
                self.reload(w, cx)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn configure(&mut self, cx: &App) -> Result<()> {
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
        choice: Option<(String, bool)>,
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
        let q = self.search.read(cx).value().to_lowercase();
        let mut list = col()
            .id("items")
            .flex_1()
            .min_h_0()
            .px_3()
            .gap_1()
            .overflow_y_scroll();
        let mut count = 0;
        for (n, item) in self.items.iter().enumerate() {
            let labels = PROVIDERS
                .iter()
                .filter(|p| item.routes.iter().any(|r| r.provider == **p))
                .map(|p| {
                    if item
                        .routes
                        .iter()
                        .any(|r| r.provider == **p && r.mode == "Disabled")
                    {
                        format!("{p} off")
                    } else {
                        p.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("  ·  ");
            if self.prompts != item.prompt
                || (!self.filter.is_empty()
                    && !item.routes.iter().any(|r| r.provider == self.filter))
                || !format!(
                    "{} {} {labels} {:?}",
                    item.name,
                    item.description,
                    self.lib.tags(item)
                )
                .to_lowercase()
                .contains(&q)
            {
                continue;
            }
            count += 1;
            let selected = self.selected == n && !self.settings;
            let title = if item.prompt {
                item.routes[0].provider.clone()
            } else {
                item.name.clone()
            };
            let subtitle = if item.prompt {
                format!(
                    "{}   ·   {}",
                    item.name,
                    if item.routes[0].linked {
                        "Linked"
                    } else if item.path.exists() {
                        "Local"
                    } else {
                        "New"
                    }
                )
            } else {
                labels
            };
            let enabled = !item.off();
            let assigned = self
                .lib
                .tags(item)
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            let line = row()
                .id(("item", n))
                .cursor_pointer()
                .flex_shrink_0()
                .rounded_lg()
                .px_3()
                .h(px(60.))
                .border_1()
                .border_color(rgb(if selected { 0x534035 } else { PANEL }))
                .when(selected, |d| d.bg(rgb(0x30251f)))
                .when(!selected, |d| d.hover(|h| h.bg(rgb(0x1e2024))))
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
                        .child(hint(subtitle).truncate().text_size(px(11.5))),
                )
                .when(!assigned.is_empty(), |d| {
                    d.child(
                        hint(assigned)
                            .max_w(px(62.))
                            .truncate()
                            .text_color(rgb(ACCENT)),
                    )
                })
                .when(!item.prompt, |d| {
                    d.child(
                        row()
                            .id(("toggle", n))
                            .py_2()
                            .cursor_pointer()
                            .child(switch(enabled))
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
        col()
            .h_full()
            .w(px(306.))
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
                            .text_color(rgb(if self.settings { ACCENT } else { DIM })),
                    ),
            )
            .child(
                row()
                    .mx_4()
                    .mb_4()
                    .bg(rgb(0x1b1c20))
                    .rounded_lg()
                    .p_1()
                    .gap_1()
                    .children(
                        [(false, "Skills", "layers"), (true, "Prompts", "file-text")]
                            .into_iter()
                            .map(|(p, s, icon)| {
                                button(s, s, icon, Do::Page(p), cx)
                                    .flex_1()
                                    .when(p == self.prompts, |d| d.bg(rgb(0x34363e)))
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
                            if self.filter.is_empty() {
                                "All providers"
                            } else {
                                &self.filter
                            },
                            "chevron-down",
                            Do::Menu(Menu::Filter),
                            cx,
                        )
                        .text_color(rgb(DIM)),
                    )
                    .child(spacer())
                    .when(!self.prompts, |d| {
                        d.child(
                            button("new", "New", "plus", Do::Menu(Menu::New), cx)
                                .text_color(rgb(ACCENT)),
                        )
                    }),
            )
            .child(list)
            .child(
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
                                    .child(dot(self.lib.config.scheduled))
                                    .child("GitHub sync"),
                            )
                            .child(hint(if self.lib.config.scheduled {
                                period(self.lib.config.interval)
                            } else {
                                "Background sync off".into()
                            })),
                    )
                    .child(
                        button("sync", "Sync", "refresh-cw", Do::Sync(false, None), cx)
                            .bg(rgb(RAISED)),
                    ),
            )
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
        let mut routes = row().flex_wrap().gap_2();
        let mut seen = Names::new();
        for r in &item.routes {
            if !seen.insert(r.provider.clone()) {
                continue;
            }
            let tone = match r.mode.as_str() {
                "Auto" | "Global" => MINT,
                "Manual" => ACCENT,
                _ => DIM,
            };
            routes = routes.child(
                row()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0x37393e))
                    .px_2()
                    .h(px(29.))
                    .text_size(px(12.))
                    .child(r.provider.clone())
                    .when(r.linked, |d| {
                        d.child(glyph("link").size(px(12.)).text_color(rgb(DIM)))
                    })
                    .child(hint(r.mode.clone()).text_color(rgb(tone))),
            );
        }
        let path = item
            .path
            .to_string_lossy()
            .replace(&*self.lib.data.parent().unwrap().to_string_lossy(), "~");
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
                    .child(button("reload", "", "refresh-cw", Do::Reload, cx).text_color(rgb(DIM)))
                    .when(dirty, |d| {
                        d.child(button("discard", "Discard", "", Do::Discard, cx))
                    })
                    .child(
                        primary("save", "Save", Do::Save, cx)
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
                    .child(
                        row()
                            .child(
                                div()
                                    .text_size(px(27.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(item.name.clone()),
                            )
                            .child(spacer())
                            .when(!item.prompt, |d| {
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
                                    .bg(rgb(0x30251f))
                                    .text_color(rgb(ACCENT)),
                                )
                            }),
                    )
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
                    .child(
                        routes.child(
                            button("link", "Link to", "link", Do::Menu(Menu::Link), cx)
                                .text_color(rgb(ACCENT)),
                        ),
                    ),
            )
            .child(
                col()
                    .mx_6()
                    .flex_1()
                    .min_h_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .overflow_hidden()
                    .child(
                        row()
                            .px_4()
                            .h(px(42.))
                            .flex_shrink_0()
                            .bg(rgb(0x1d1e22))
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
        for p in PROVIDERS {
            providers = providers.child(
                button(
                    format!("provider-{p}"),
                    p,
                    if self.lib.shown(p) { "check" } else { "" },
                    Do::Provider(p.into()),
                    cx,
                )
                .bg(rgb(RAISED))
                .text_color(rgb(if self.lib.shown(p) { MINT } else { DIM })),
            );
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
                .text_color(rgb(if on { ACCENT } else { DIM })),
            );
        }
        let m = self
            .minutes
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .unwrap_or(0);
        let repository = row()
            .child(div().flex_1().child(Input::new(&self.repo)))
            .child(hint("/"))
            .child(div().w(px(160.)).child(Input::new(&self.directory)))
            .child(button("configure", "Save", "", Do::Configure, cx).bg(rgb(RAISED)));
        let commands = row()
            .flex_wrap()
            .when(self.lib.shown("Claude"), |d| {
                d.child(
                    button(
                        "links",
                        "Create missing Claude links",
                        if cfg.links { "check" } else { "plus" },
                        Do::Links,
                        cx,
                    )
                    .text_color(rgb(if cfg.links { MINT } else { DIM })),
                )
            })
            .child(spacer())
            .child(button(
                "preview",
                "Preview",
                "search",
                Do::Sync(true, None),
                cx,
            ))
            .child(primary("run", "Sync now", Do::Sync(false, None), cx));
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
                d.child(button("stop", "Turn off", "", Do::Timer(false), cx))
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
            .child(block().child(head("Visible providers")).child(hint("Choose which providers appear in the library and link menus.")).child(providers))
            .child(block().child(head("GitHub repository")).child(repository).child(commands))
            .child(block().child(head("Tags to sync")).child(hint("Choose folders to sync. Preview finds existing tags in your repository.")).child(tags).child(add_tag))
            .child(block().child(timer).child(hint("Runs while Ostrata is closed. Notifications appear only when files or links change.")).child(frequency))
            .when(!self.report.time.is_empty(),|d|d.child(block().child(head(&format!("Sync report   ·   {}",self.report.time))).child(hint(self.report.summary()))));
        for c in &self.report.conflicts {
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
                                    Do::Sync(false, Some((c.key.clone(), true))),
                                    cx,
                                )
                                .bg(rgb(RAISED)),
                            )
                            .child(
                                button(
                                    format!("remote-{}", c.name),
                                    "Keep GitHub",
                                    "",
                                    Do::Sync(false, Some((c.key.clone(), false))),
                                    cx,
                                )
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
            .bg(rgb(0x24262b))
            .border_1()
            .border_color(rgb(0x42454e))
            .occlude();
        match m {
            Menu::Filter => {
                panel = panel.top(px(196.)).left(px(14.)).child(
                    button("all", "All providers", "", Do::Filter(String::new()), cx)
                        .justify_start(),
                );
                for p in PROVIDERS.into_iter().filter(|p| self.lib.shown(p)) {
                    panel = panel.child(
                        button(
                            p,
                            p,
                            if self.filter == p { "check" } else { "" },
                            Do::Filter(p.into()),
                            cx,
                        )
                        .justify_start(),
                    )
                }
            }
            Menu::New => {
                panel = panel
                    .left(px(15.))
                    .top(px(196.))
                    .child("Create a skill")
                    .child(Input::new(&self.name))
                    .child(primary("create", "Create", Do::Create, cx))
            }
            Menu::Tag => {
                panel = panel.right(px(24.)).top(px(123.)).child(hint(
                    "Assign tags · removing a synced tag removes its GitHub copy at next sync.",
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
            Menu::Link => {
                panel = panel
                    .top(px(196.))
                    .left(px(330.))
                    .child(hint("Link this source to another provider"));
                if let Some(item) = self.items.get(self.selected) {
                    for p in PROVIDERS
                        .into_iter()
                        .filter(|p| self.lib.shown(p) && (!item.prompt || *p != "Agents"))
                    {
                        let dest = if item.prompt {
                            self.lib.prompt(p)
                        } else {
                            self.lib.skill(p, &item.name)
                        };
                        let source = if item.prompt {
                            &item.path
                        } else {
                            item.folder()
                        };
                        let same = dest.canonicalize().ok().as_deref() == Some(source);
                        if !exists(&dest) || (same && dest.is_symlink()) {
                            panel = panel.child(
                                button(
                                    format!("link-{p}"),
                                    format!("{} {p}", if same { "Unlink" } else { "Link to" }),
                                    "link",
                                    Do::Link(p.into()),
                                    cx,
                                )
                                .justify_start(),
                            );
                        } else if item.prompt
                            && !same
                            && dest.is_file()
                            && !dest.is_symlink()
                            && source.is_file()
                        {
                            panel = panel.child(
                                button(
                                    format!("backup-{p}"),
                                    format!("Back up & link {p}"),
                                    "link",
                                    Do::Backup(p.into()),
                                    cx,
                                )
                                .justify_start()
                                .text_color(rgb(ACCENT)),
                            );
                        } else {
                            panel = panel.child(
                                hint(format!(
                                    "{p}   ·   {}",
                                    if same { "Source" } else { "Already has a file" }
                                ))
                                .px_2()
                                .py_1(),
                            );
                        }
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
        let mut main = col().flex_1().min_w_0().h_full();
        if self.busy || !self.notice.is_empty() {
            main = main.child(
                row()
                    .px_5()
                    .py_2()
                    .bg(rgb(0x302822))
                    .text_color(rgb(if self.error { 0xff9a87 } else { ACCENT }))
                    .child(div().flex_1().truncate().child(if self.busy {
                        "Working…".into()
                    } else {
                        self.notice.clone()
                    }))
                    .child(button("dismiss", "", "x", Do::Close, cx)),
            );
        }
        if self.settings {
            main = main.child(self.preferences(cx))
        } else {
            main = main.child(self.document(cx))
        }
        row()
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
pub fn launch(lib: Library) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1180.), px(800.)),
                    cx,
                ))),
                window_min_size: Some(size(px(930.), px(640.))),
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
