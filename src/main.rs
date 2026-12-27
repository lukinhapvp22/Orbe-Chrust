#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod assets;
mod bridge;
mod charset;
mod chromium;
mod engine;
mod find;
mod http_port;
mod mime;
mod model;
mod net;
mod protocol;
mod ui;

use eframe::egui::*;
use engine::{Follow, View};
use model::Link;
use model::*;
use net::{Network, Page, DEMO};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
#[derive(Default)]
struct Tab {
    stack: Vec<String>,
    at: usize,
    title: String,
    query: String,
    view: Option<Box<View>>,
    load: Option<Receiver<Page>>,
    error: String,
    zoom: i32,
    retry_html: Option<String>,
}
impl Tab {
    fn new() -> Self {
        Self {
            title: "Nova guia".into(),
            zoom: 100,
            ..Default::default()
        }
    }
    fn url(&self) -> &str {
        self.stack.get(self.at).map(String::as_str).unwrap_or("")
    }
    fn start(&mut self, url: String, ctx: &Context, net: &Network, append: bool) {
        if append {
            self.stack.truncate(self.at + 1);
            self.stack.push(url.clone());
            self.at = self.stack.len() - 1;
        }
        self.retry_html = None;
        self.error.clear();
        self.view = None;
        self.query.clear();
        self.load = None;
        if url.is_empty() {
            self.title = "Nova guia".into();
            return;
        }
        self.title = if url == DEMO {
            "Primeiros passos".into()
        } else {
            domain(&url)
        };
        self.load = Some(net.load(url, ctx.clone()));
    }
    fn poll(&mut self, ctx: &Context, net: &Network) -> Option<Link> {
        let result = match self.load.as_ref()?.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            _ => Err("Não foi possível carregar. Tente novamente.".into()),
        };
        self.load = None;
        match result {
            Err(e) => {
                self.error = e;
                None
            }
            Ok((url, html, permit, policy)) => {
                let status = policy.status;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    View::from_page(ctx, net, &url, &html, policy)
                }));
                let Ok(mut v) = result else {
                    self.error = "Falha ao interpretar o documento".into();
                    return None;
                };
                v.scripts_allowed = permit;
                if status >= 400 {
                    v.status = format!("HTTP {status} • solicitação recusada ou indisponível");
                }
                if url == DEMO {
                    if let Err(e) = v.toggle_script(ctx, net) {
                        v.status = e;
                    }
                }
                let title = v.title();
                let entry = Link::new(&title, &url);
                self.stack[self.at] = url.clone();
                self.title = entry.title.clone();
                if url.starts_with("https://") || url.starts_with("http://") {
                    self.retry_html = Some(html);
                }
                self.view = Some(Box::new(v));
                Some(entry)
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Panel {
    #[default]
    None,
    Menu,
    Settings,
    History,
    Bookmarks,
    All,
    Add,
    Info,
    Find,
}
#[derive(Clone, Default)]
enum Action {
    #[default]
    Idle,
    New,
    Window(bool),
    Select(usize),
    Close(usize),
    Reopen,
    Move(usize, usize),
    Go(String),
    Open(String),
    Back,
    Next,
    Refresh,
    Stop,
    Focus,
    Star,
    Panel(Panel),
    Zoom(i32),
    Full,
    Exit,
    Bar,
    Script,
}
// Retain navigation entries only. Reopening never revives a worker,
// submitted form data, script permission, or a previous document.
struct Closed {
    position: usize,
    stack: Vec<String>,
    at: usize,
    zoom: i32,
}
struct Browser {
    tabs: Vec<Tab>,
    idx: usize,
    closed: Vec<Closed>,
    store: Store,
    net: Network,
    addr: String,
    focus: bool,
    changed: bool,
    full: bool,
    panel: Panel,
    filter: String,
    tile_title: String,
    tile_url: String,
    notice: Option<(String, Instant)>,
    first: usize,
    confirm: bool,
    save_session: bool,
}
impl Browser {
    fn new(
        ctx: &Context,
        path: PathBuf,
        private: bool,
        window: bool,
        requested: Option<String>,
    ) -> Self {
        let initial = read(&path);
        let warning = initial.is_err();
        let mut data = initial.unwrap_or_default();
        data.settings.engine = data.settings.engine.min(2);
        data.settings.accent = data.settings.accent.min(3);
        if private {
            data.history.clear();
            data.session.clear();
            data.settings.dark = true
        }
        let session = if let Some(url) = requested {
            vec![url]
        } else if !window && !private && data.settings.restore {
            data.session.clone()
        } else {
            vec![]
        };
        let mut b = Self {
            tabs: vec![],
            idx: 0,
            closed: vec![],
            net: Network::new(),
            store: Store {
                path,
                private,
                data,
            },
            addr: String::new(),
            focus: false,
            changed: false,
            full: false,
            panel: Panel::None,
            filter: String::new(),
            tile_title: String::new(),
            tile_url: String::new(),
            notice: None,
            first: 0,
            confirm: false,
            save_session: !private && !window,
        };
        for url in session
            .into_iter()
            .filter(|s| s == DEMO || web(s).is_some())
            .take(20)
        {
            b.open(ctx, url)
        }
        if b.tabs.is_empty() {
            b.open(ctx, String::new())
        }
        if warning {
            b.tell("Não foi possível ler o perfil. O arquivo original foi preservado.")
        }
        b
    }
    fn tab(&self) -> &Tab {
        &self.tabs[self.idx]
    }
    fn tell(&mut self, text: &str) {
        self.notice = Some((text.into(), Instant::now()))
    }
    fn edit(&mut self, f: impl FnOnce(&mut Data)) {
        if self.store.change(f).is_err() {
            self.tell("Não foi possível salvar os dados do perfil.")
        }
    }
    fn select(&mut self, index: usize) {
        self.idx = index.min(self.tabs.len() - 1);
        self.addr = self.tab().url().into();
        self.changed = false;
        self.focus = false;
        self.panel = Panel::None
    }
    fn open(&mut self, ctx: &Context, url: String) {
        let mut t = Tab::new();
        if !url.is_empty() {
            t.start(url, ctx, &self.net, true)
        }
        self.tabs.push(t);
        self.select(self.tabs.len() - 1);
    }
    fn save(&mut self) {
        if self.save_session {
            let urls = if self.store.data.settings.restore {
                self.tabs
                    .iter()
                    .map(|t| t.url().to_owned())
                    .filter(|s| !s.is_empty())
                    .take(20)
                    .collect()
            } else {
                vec![]
            };
            self.edit(move |d| d.session = urls)
        }
    }
    fn poll(&mut self, ctx: &Context) {
        let mut fresh = vec![];
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if let Some(view) = &mut t.view {
                if let Some(title) = view.poll_script() {
                    t.title = title;
                }
            }
            if let Some(link) = t.poll(ctx, &self.net) {
                if i == self.idx && !self.changed {
                    self.addr = link.url.clone()
                }
                if !self.store.private && link.url != DEMO {
                    fresh.push(link)
                }
            }
        }
        if !fresh.is_empty() {
            self.edit(|d| {
                for l in fresh {
                    d.record(l)
                }
            })
        }
    }
    fn command(&mut self, ctx: &Context, act: Action) {
        use Action::*;
        if matches!(act, Idle) {
            return;
        }
        let old = self.panel;
        if old == crate::Panel::Find {
            if let Some(v) = self.tabs[self.idx].view.as_mut() {
                v.find.query.clear();
                v.search(ctx, 0)
            }
        }
        self.panel = crate::Panel::None;
        self.confirm = false;
        let i = self.idx;
        if !matches!(act, Focus | Zoom(_) | Bar | Full) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id)
                }
            });
            self.changed = false;
            self.addr = self.tab().url().to_owned()
        }
        match act {
            Idle => (),
            Script => {
                let result = if let Some(view) = self.tabs[i].view.as_mut() {
                    view.toggle_script(ctx, &self.net)
                        .map(|_| view.status.clone())
                } else {
                    Err("Abra uma página primeiro.".into())
                };
                self.tell(&result.unwrap_or_else(|e| e))
            }
            New => {
                self.open(ctx, String::new());
                self.focus = true
            }
            Window(private) => {
                let launched = std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .arg(if private { "--privada" } else { "--janela" })
                        .spawn()
                });
                if launched.is_err() {
                    self.tell("Não foi possível abrir outra janela")
                }
            }
            Select(j) => self.select(j),
            Close(j) if j < self.tabs.len() => {
                if self.tabs.len() == 1 {
                    ctx.send_viewport_cmd(ViewportCommand::Close)
                } else {
                    let t = self.tabs.remove(j);
                    self.closed.push(Closed {
                        position: j,
                        stack: t.stack,
                        at: t.at,
                        zoom: t.zoom,
                    });
                    if self.closed.len() > 25 {
                        self.closed.remove(0);
                    }
                    self.select(i.saturating_sub(usize::from(j < i)));
                }
            }
            Reopen => {
                if let Some(prev) = self.closed.pop() {
                    let pos = prev.position.min(self.tabs.len());
                    let mut tab = Tab {
                        stack: prev.stack,
                        at: prev.at,
                        zoom: prev.zoom,
                        ..Tab::new()
                    };
                    let url = tab.url().to_owned();
                    tab.start(url, ctx, &self.net, false);
                    self.tabs.insert(pos, tab);
                    self.select(pos)
                } else {
                    self.tell("Nenhuma guia fechada")
                }
            }
            Move(a, b) if a != b && b < self.tabs.len() && a < self.tabs.len() => {
                let t = self.tabs.remove(a);
                self.tabs.insert(b, t);
                self.select(b)
            }
            Go(ref s) | Open(ref s) => {
                let input = s.trim();
                let dest = if input == DEMO {
                    Some(DEMO.to_owned())
                } else if matches!(act, Open(_)) {
                    web(input)
                } else {
                    resolve(input, self.store.data.settings.engine)
                };
                if let Some(url) = dest {
                    if matches!(act, Open(_)) {
                        self.open(ctx, url)
                    } else {
                        self.tabs[i].start(url.clone(), ctx, &self.net, true);
                        self.addr = url;
                    }
                } else {
                    self.tell("Use um endereço HTTP ou HTTPS válido.")
                }
            }
            Back | Next | Refresh => {
                let t = &mut self.tabs[i];
                if matches!(act, Back) && t.at > 0 {
                    t.at -= 1
                } else if matches!(act, Next) && t.at + 1 < t.stack.len() {
                    t.at += 1
                } else if !matches!(act, Refresh) {
                    return;
                }
                let u = t.url().to_owned();
                t.start(u.clone(), ctx, &self.net, false);
                self.addr = u;
            }
            Stop => {
                let t = &mut self.tabs[i];
                if t.load.take().is_some() {
                    t.error = "Carregamento interrompido".into()
                }
            }
            Focus => {
                self.focus = true;
                self.changed = false;
                self.addr = self.tab().url().to_owned()
            }
            Star => {
                let l = Link::new(&self.tab().title, self.tab().url());
                if web(&l.url).is_some() {
                    self.edit(|d| d.star(l));
                    self.tell(if self.starred() {
                        "Página adicionada aos favoritos"
                    } else {
                        "Página removida dos favoritos"
                    })
                } else {
                    self.tell("Abra uma página da web para adicioná-la aos favoritos.")
                }
            }
            Panel(p) => {
                if p != old {
                    self.panel = p;
                    self.filter.clear();
                    self.tile_title.clear();
                    self.tile_url.clear()
                }
            }
            Zoom(z) => {
                self.tabs[i].zoom = if z == 0 {
                    100
                } else {
                    (self.tab().zoom + z).clamp(50, 250)
                };
                if old == crate::Panel::Menu {
                    self.panel = old
                }
            }
            Full => {
                self.full = !self.full;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.full))
            }
            Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Bar => self.edit(|d| d.settings.bar = !d.settings.bar),
            _ => (),
        }
        ctx.request_repaint()
    }
    fn starred(&self) -> bool {
        self.store
            .data
            .bookmarks
            .iter()
            .any(|l| l.url == self.tab().url())
    }
    fn keys(&mut self, ctx: &Context) -> Action {
        use Action::*;
        ctx.input_mut(|i| {
            let m = i.modifiers;
            if i.key_pressed(Key::Escape) {
                if self.panel != crate::Panel::None {
                    return Panel(crate::Panel::None);
                }
                if self.full {
                    return Full;
                }
                if self.tab().load.is_some() {
                    return Stop;
                }
                return Select(self.idx);
            }
            if i.key_pressed(Key::F11) {
                return Full;
            }
            if i.key_pressed(Key::F5) {
                return Refresh;
            }
            if m.alt && i.key_pressed(Key::ArrowLeft) {
                return Back;
            }
            if m.alt && i.key_pressed(Key::ArrowRight) {
                return Next;
            }
            if m.alt && i.key_pressed(Key::Home) {
                return New;
            }
            if !m.command {
                return Idle;
            }
            if i.consume_key(m, Key::Tab) {
                let n = self.tabs.len();
                return Select((self.idx + if m.shift { n - 1 } else { 1 }) % n);
            }
            for (j, k) in [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ]
            .into_iter()
            .enumerate()
            {
                if i.key_pressed(k) {
                    return Select(if j == 8 { self.tabs.len() - 1 } else { j });
                }
            }
            for (k, a) in [
                (Key::T, if m.shift { Reopen } else { New }),
                (Key::W, Close(self.idx)),
                (Key::F, Panel(crate::Panel::Find)),
                (Key::L, Focus),
                (Key::K, Focus),
                (Key::N, Window(m.shift)),
                (Key::D, Star),
                (Key::H, Panel(crate::Panel::History)),
                (Key::R, Refresh),
                (Key::Minus, Zoom(-10)),
                (Key::Equals, Zoom(10)),
                (Key::Plus, Zoom(10)),
                (Key::Num0, Zoom(0)),
            ] {
                if i.consume_key(m, k) {
                    return a;
                }
            }
            if m.shift && i.key_pressed(Key::B) {
                return Bar;
            }
            if m.shift && i.key_pressed(Key::O) {
                return Panel(crate::Panel::Bookmarks);
            }
            Idle
        })
    }
}
impl eframe::App for Browser {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.frame(ctx)
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save()
    }
}
fn settings(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    ctx.options_mut(|o| o.zoom_with_keyboard = false)
}
fn icon() -> IconData {
    let mut rgba = Vec::new();
    for y in 0..64 {
        for x in 0..64 {
            let u = x as f32 - 31.5;
            let v = y as f32 - 31.5;
            let r = u.hypot(v);
            let color = if r > 31. {
                [0, 0, 0, 0]
            } else if r < 12. {
                [33, 84, 208, 255]
            } else if r < 16. {
                [255, 255, 255, 255]
            } else if u - v > 0. {
                [48, 177, 230, 255]
            } else {
                [54, 93, 214, 255]
            };
            rgba.extend(color)
        }
    }
    IconData {
        rgba,
        width: 64,
        height: 64,
    }
}
fn main() -> eframe::Result {
    let path = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|s| PathBuf::from(s).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir)
        .join("OrbeRust");
    let args: Vec<_> = std::env::args().skip(1).collect();
    let private = args.iter().any(|a| a == "--privada");
    let window = args.iter().any(|a| a == "--janela");
    let requested = args.iter().find_map(|s| {
        if s == "--demo" {
            Some(DEMO.into())
        } else {
            web(s)
        }
    });
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(icon())
            .with_decorations(false)
            .with_inner_size([1260., 810.])
            .with_min_inner_size([690., 480.]),
        ..Default::default()
    };
    eframe::run_native(
        "Orbe Chrust",
        options,
        Box::new(move |cc| {
            settings(&cc.egui_ctx);
            Ok(Box::new(Browser::new(
                &cc.egui_ctx,
                path,
                private,
                window,
                requested,
            )))
        }),
    )
}
#[cfg(test)]
mod browser_tests {
    use super::*;
    fn headless() -> (Context, Browser) {
        let ctx = Context::default();
        settings(&ctx);
        let browser = Browser::new(&ctx, PathBuf::from("no-profile-test"), false, true, None);
        (ctx, browser)
    }
    fn step(ctx: &Context, b: &mut Browser, events: Vec<Event>) -> FullOutput {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.));
        ctx.run(
            RawInput {
                screen_rect: Some(r),
                events,
                ..Default::default()
            },
            |ctx| b.frame(ctx),
        )
    }
    #[test]
    fn gui() {
        let (ctx, mut b) = headless();
        step(&ctx, &mut b, vec![]);
        let pos = pos2(311., 22.);
        for pressed in [true, false] {
            step(
                &ctx,
                &mut b,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(b.tabs.len(), 2);
        b.command(&ctx, Action::Go(DEMO.into()));
        b.command(&ctx, Action::Close(1));
        assert_eq!(b.tabs.len(), 1);
        b.command(&ctx, Action::Reopen);
        assert_eq!(b.tab().url(), DEMO);
        b.command(&ctx, Action::Zoom(10));
        assert_eq!(b.tab().zoom, 110);
        b.command(&ctx, Action::Select(0));
        assert_eq!(b.tab().zoom, 100);
        for p in [
            Panel::Menu,
            Panel::Settings,
            Panel::History,
            Panel::Bookmarks,
            Panel::Add,
            Panel::All,
            Panel::Info,
        ] {
            b.command(&ctx, Action::Panel(p));
            step(&ctx, &mut b, vec![]);
            step(&ctx, &mut b, vec![]);
        }
    }
    #[test]
    fn reopen_stack() {
        let (ctx, mut b) = headless();
        b.command(&ctx, Action::Go(DEMO.into()));
        b.command(&ctx, Action::Go(DEMO.into()));
        b.command(&ctx, Action::Zoom(30));
        b.command(&ctx, Action::Back);
        b.command(&ctx, Action::New);
        b.command(&ctx, Action::Close(0));
        b.command(&ctx, Action::Reopen);
        assert_eq!(b.idx, 0);
        assert_eq!(b.tab().zoom, 130);
        assert_eq!(b.tab().at, 0);
        assert_eq!(b.tab().stack.len(), 2);
        b.command(&ctx, Action::Next);
        assert_eq!(b.tab().at, 1);
    }
    #[test]
    fn history() {
        let (ctx, mut b) = headless();
        b.command(&ctx, Action::Go(DEMO.to_string()));
        b.command(&ctx, Action::Go(DEMO.to_string()));
        b.command(&ctx, Action::Back);
        assert_eq!(b.tab().at, 0);
        b.command(&ctx, Action::Next);
        assert_eq!(b.tab().at, 1);
        b.command(&ctx, Action::Back);
        b.command(&ctx, Action::Go(DEMO.into()));
        assert_eq!(b.tab().stack.len(), 2);
        for _ in 0..50 {
            step(&ctx, &mut b, vec![]);
            if b.tab().view.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20))
        }
        assert!(b.tab().title.contains("Primeiros passos"));
        assert!(b.tab().view.is_some())
    }
}

#[cfg(test)]
mod field_tests {
    use super::*;
    #[test]
    fn enter_url() {
        let ctx = Context::default();
        settings(&ctx);
        let mut app = Browser::new(&ctx, PathBuf::from("no-profile-test"), false, true, None);
        let paint = |app: &mut Browser, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1120., 720.))),
                    events,
                    ..Default::default()
                },
                |c| app.frame(c),
            );
        };
        paint(&mut app, vec![]);
        app.command(&ctx, Action::Focus);
        paint(&mut app, vec![]);
        paint(&mut app, vec![Event::Text(DEMO.into())]);
        assert_eq!(app.addr, DEMO);
        paint(
            &mut app,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(app.tab().url(), DEMO);
    }
}

#[cfg(all(test, target_os = "linux", feature = "site-tests"))]
mod live_sites;
