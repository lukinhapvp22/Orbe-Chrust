// Bridge between the browser UI and the Rust HTML/CSS renderer.
use crate::net::{Network, Resources};
use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{Document, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_traits::{
    events::*,
    navigation::*,
    net::AbortController,
    shell::{ColorScheme, Viewport},
    time::Timestamp,
};
use eframe::egui::{Key as EKey, *};
use keyboard_types::{Code, Key as K, Location, Modifiers as Mods, NamedKey};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use url::Url;

pub enum Follow {
    Url(String, bool),
    Blocked,
}
struct Navigator(Sender<Follow>);
impl NavigationProvider for Navigator {
    fn navigate_to(&self, options: NavigationOptions) {
        let cmd = if options.method.as_str() == "GET" {
            Follow::Url(
                options.url.to_string(),
                options.target == NavigationTarget::Blank,
            )
        } else {
            Follow::Blocked
        };
        let _ = self.0.send(cmd);
    }
}
pub struct View {
    pub find: crate::find::Search,
    pub scripts_allowed: bool,
    script: Option<crate::bridge::Bridge>,
    pub status: String,
    doc: HtmlDocument,
    dirty: Arc<AtomicBool>,
    rx: Receiver<Follow>,
    abort: Option<AbortController>,
    start: Instant,
    texture: Option<TextureHandle>,
    anchor: Option<String>,
    drag: bool,
    prev: Option<Pos2>,
    send: Sender<Follow>,
    base: Url,
}
impl Drop for View {
    fn drop(&mut self) {
        if let Some(a) = self.abort.take() {
            a.abort()
        }
    }
}
impl View {
    #[cfg(test)]
    pub fn new(ctx: &Context, network: &Network, url: &str, text: &str) -> Self {
        Self::from_page(ctx, network, url, text, Default::default())
    }
    pub fn from_page(
        ctx: &Context,
        network: &Network,
        url: &str,
        text: &str,
        policy: crate::assets::Policy,
    ) -> Self {
        let base = Url::parse(url).unwrap();
        let dirty = Arc::new(AtomicBool::new(true));
        let abort = AbortController::default();
        let (send, rx) = mpsc::channel();
        let resources = Resources {
            policy,
            network: network.clone(),
            origin: base.clone(),
            ctx: ctx.clone(),
            dirty: dirty.clone(),
        };
        let config = DocumentConfig {
            base_url: Some(url.into()),
            abort_signal: Some(abort.signal.clone()),
            net_provider: Some(Arc::new(resources)),
            navigation_provider: Some(Arc::new(Navigator(send.clone()))),
            ..Default::default()
        };
        let doc = HtmlDocument::from_html(text, config);
        let anchor = base.fragment().map(str::to_string);
        Self {
            find: Default::default(),
            scripts_allowed: false,
            script: None,
            status: "Scripts desativados".into(),
            doc,
            dirty,
            rx,
            abort: Some(abort),
            start: Instant::now(),
            texture: None,
            anchor,
            drag: false,
            prev: None,
            send,
            base,
        }
    }
    pub fn search(&mut self, ctx: &Context, delta: i32) {
        self.find.update(&mut self.doc, delta);
        self.dirty.store(true, Ordering::Release);
        ctx.request_repaint()
    }
    pub fn scripting(&self) -> bool {
        self.script.is_some()
    }
    pub fn toggle_script(&mut self, ctx: &Context, net: &Network) -> Result<(), String> {
        if self.script.take().is_some() {
            self.status = "Processo encerrado. Recarregue para restaurar a página.".into();
            return Ok(());
        }
        if !self.scripts_allowed {
            return Err("Este documento não permite o modo de scripts.".into());
        }
        self.script = Some(crate::bridge::Bridge::start(
            &self.doc,
            &self.base,
            net,
            ctx,
            self.title(),
        )?);
        self.status = "Iniciando interpretador…".into();
        Ok(())
    }
    pub fn poll_script(&mut self) -> Option<String> {
        let update = self.script.as_ref()?.poll(&mut self.doc)?;
        self.dirty.store(true, Ordering::Release);
        match update {
            Ok((title, errors)) => {
                self.status = if errors == 0 {
                    "JavaScript ativo • suporte parcial".into()
                } else {
                    format!("JavaScript • {errors} erro(s) no último evento")
                };
                title
            }
            Err(e) => {
                self.script = None;
                self.status = e;
                None
            }
        }
    }
    pub fn title(&self) -> String {
        self.doc
            .find_title_node()
            .map(|n| {
                n.text_content()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    }
    fn time(&self) -> Timestamp {
        Timestamp::from_duration(self.start.elapsed())
    }
    fn emit(&mut self, data: UiEventData) {
        let time = self.time();
        self.doc.handle_ui_event(UiEvent::new(data, time));
        self.dirty.store(true, Ordering::Release)
    }
    fn pointer(&self, p: Pos2, held: bool) -> BlitzPointerEvent {
        let scroll = self.doc.viewport_scroll();
        BlitzPointerEvent {
            id: BlitzPointerId::MOUSE,
            is_primary: true,
            coords: PointerCoords {
                page_x: p.x + scroll.x as f32,
                page_y: p.y + scroll.y as f32,
                client_x: p.x,
                client_y: p.y,
                screen_x: p.x,
                screen_y: p.y,
            },
            button: MouseEventButton::Main,
            buttons: if held {
                MouseEventButtons::Primary
            } else {
                MouseEventButtons::empty()
            },
            mods: Mods::empty(),
            details: Default::default(),
            element: Default::default(),
            active_pointers: Default::default(),
        }
    }
    fn link(&self, p: Pos2) -> Option<String> {
        let mut n = self.doc.get_node(self.doc.element_from_point(p.x, p.y)?)?;
        loop {
            if let Some(h) = n.attr("href".into()) {
                return Some(self.base.join(h).ok()?.into());
            }
            n = n.parent_node()?;
        }
    }
    fn key(&mut self, key: K, text: Option<&str>, shift: bool) {
        let mut ev = BlitzKeyEvent {
            key,
            code: Code::Unidentified,
            modifiers: if shift { Mods::SHIFT } else { Mods::empty() },
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: text.map(Into::into),
        };
        self.emit(UiEventData::KeyDown(ev.clone()));
        ev.state = KeyState::Released;
        self.emit(UiEventData::KeyUp(ev))
    }
    fn keyboard(&mut self, ctx: &Context) {
        for e in ctx.input(|i| i.events.clone()) {
            match e {
                Event::Text(s) if !s.is_empty() => {
                    self.key(K::Character(s.clone()), Some(&s), false)
                }
                Event::Paste(s) => self.emit(UiEventData::Paste(s)),
                Event::Copy => {
                    if let Some(s) = self.doc.get_selected_text() {
                        ctx.copy_text(s)
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers: m,
                    ..
                } if !m.command && !m.alt => {
                    let k = match key {
                        EKey::Enter => NamedKey::Enter,
                        EKey::Backspace => NamedKey::Backspace,
                        EKey::Delete => NamedKey::Delete,
                        EKey::ArrowLeft => NamedKey::ArrowLeft,
                        EKey::ArrowRight => NamedKey::ArrowRight,
                        EKey::ArrowUp => NamedKey::ArrowUp,
                        EKey::ArrowDown => NamedKey::ArrowDown,
                        EKey::Home => NamedKey::Home,
                        EKey::End => NamedKey::End,
                        EKey::Tab => NamedKey::Tab,
                        EKey::PageDown => NamedKey::PageDown,
                        EKey::PageUp => NamedKey::PageUp,
                        _ => continue,
                    };
                    self.key(K::Named(k), None, m.shift)
                }
                _ => {}
            }
        }
    }
    pub(crate) fn render(&mut self, vp: Viewport) -> Vec<u8> {
        let (w, h) = vp.window_size;
        if &vp != self.doc.viewport() {
            self.doc.set_viewport(vp)
        }
        self.doc.handle_messages();
        let time = self.time();
        self.doc.resolve_and_settle(time, None);
        if !self.pending_layout() {
            if let Some(a) = self.anchor.take() {
                self.doc.scroll_to_fragment(&a);
            }
        }
        let mut buf = vec![];
        let mut raster = VelloCpuImageRenderer::new(w, h);
        raster.render_to_vec(
            |scene| blitz_paint::paint_scene(scene, &mut self.doc, 1.0, w, h, 0, 0),
            &mut buf,
        );
        buf
    }
    pub(crate) fn pending_layout(&self) -> bool {
        self.doc.has_pending_critical_resources()
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        zoom: f32,
        dark: bool,
        enabled: bool,
    ) -> Option<Follow> {
        let ctx = ui.ctx().clone();
        let scale = ctx
            .pixels_per_point()
            .min(4096. / rect.width())
            .min(3072. / rect.height());
        let w = (rect.width() * scale).round().max(1.) as u32;
        let h = (rect.height() * scale).round().max(1.) as u32;
        let mut vp = Viewport::new(
            w,
            h,
            scale,
            if dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
        );
        vp.zoom = zoom;
        let resp = ui.interact(rect, Id::new("web"), Sense::click_and_drag());
        if self.texture.is_some() && enabled {
            let pp = ctx
                .pointer_latest_pos()
                .filter(|_| resp.hovered() || self.drag)
                .map(|p| ((p - rect.min) / zoom).to_pos2());
            if let Some(p) = pp {
                if self.prev != Some(p) {
                    self.emit(UiEventData::PointerMove(self.pointer(p, self.drag)))
                }
                let link = self.link(p);
                if link.is_some() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                } else if matches!(self.doc.get_cursor(),Some(c) if format!("{c:?}")=="Text") {
                    ctx.set_cursor_icon(CursorIcon::Text)
                }
                let (press, release, middle, ctrl, scroll) = ctx.input(|i| {
                    (
                        i.pointer.primary_pressed(),
                        i.pointer.primary_released(),
                        i.pointer.button_clicked(PointerButton::Middle),
                        i.modifiers.command,
                        i.smooth_scroll_delta,
                    )
                });
                if let Some(url) = link.filter(|_| middle || ctrl && press) {
                    let _ = self.send.send(Follow::Url(url, true));
                } else if press {
                    self.drag = true;
                    self.emit(UiEventData::PointerDown(self.pointer(p, true)))
                }
                if release && self.drag {
                    self.drag = false;
                    self.emit(UiEventData::PointerUp(self.pointer(p, false)));
                    if resp.clicked() {
                        if let (Some(script), Some(id)) =
                            (&self.script, self.doc.element_from_point(p.x, p.y))
                        {
                            script.click(&self.doc, id)
                        }
                    }
                }
                if scroll != Vec2::ZERO && !ctrl {
                    self.doc
                        .scroll_viewport_by((scroll.x / zoom) as f64, (scroll.y / zoom) as f64);
                    self.dirty.store(true, Ordering::Release)
                }
            } else if let Some(p) = self.prev {
                self.emit(UiEventData::PointerLeave(self.pointer(p, false)))
            }
            self.prev = pp;
            if !ctx.wants_keyboard_input() {
                self.keyboard(&ctx)
            }
        }
        let redraw = self.dirty.swap(false, Ordering::AcqRel)
            || self.doc.viewport() != &vp
            || self.texture.is_none()
            || self.doc.is_animating();
        if redraw {
            let rgba = self.render(vp);
            let img = ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba);
            if let Some(t) = &mut self.texture {
                t.set(img, TextureOptions::LINEAR)
            } else {
                self.texture = Some(ctx.load_texture("document", img, TextureOptions::LINEAR))
            }
            if self.doc.is_animating() {
                ctx.request_repaint_after(Duration::from_millis(40))
            }
        }
        ui.painter().rect_filled(rect, 0, Color32::WHITE);
        if let Some(t) = self.texture.as_ref() {
            ui.painter().image(
                t.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        if self.pending_layout() {
            ui.put(
                Rect::from_center_size(rect.center(), Vec2::splat(30.)),
                Spinner::new(),
            );
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        if let Some(url) = self.prev.and_then(|p| self.link(p)) {
            let p = ui.painter().with_clip_rect(rect);
            let g = p.layout_no_wrap(
                url.chars().take(110).collect(),
                FontId::proportional(12.),
                Color32::from_gray(45),
            );
            let r = Rect::from_min_size(
                rect.left_bottom() - vec2(0., 24.),
                vec2(g.size().x + 18., 24.),
            );
            p.rect_filled(r, 5, Color32::from_gray(238));
            p.galley(r.min + vec2(9., 4.), g, Color32::BLACK);
        }
        self.rx.try_recv().ok()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_and_link() {
        let net = Network::new();
        let mut v=View::new(&Context::default(),&net,"https://example.org/a","<title>Teste</title><style>body{margin:0}a{display:block;width:160px;height:60px;background:#ff0000}</style><a href='/b'>Link</a>");
        let pixels = v.render(Viewport::new(400, 240, 1., ColorScheme::Light));
        assert_eq!(v.title(), "Teste");
        assert_eq!(pixels.len(), 400 * 240 * 4);
        let idx = (400 * 40 + 100) * 4;
        assert_eq!(&pixels[idx..idx + 4], &[255, 0, 0, 255]);
        let p = pos2(60., 30.);
        assert_eq!(v.link(p).unwrap(), "https://example.org/b");
        v.emit(UiEventData::PointerMove(v.pointer(p, false)));
        v.emit(UiEventData::PointerDown(v.pointer(p, true)));
        v.emit(UiEventData::PointerUp(v.pointer(p, false)));
        assert!(
            matches!(v.rx.try_recv(),Ok(Follow::Url(ref u,false)) if u=="https://example.org/b")
        );
    }
    #[test]
    fn sample() {
        let mut v = View::new(
            &Context::default(),
            &Network::new(),
            crate::net::DEMO,
            include_str!("demo.txt"),
        );
        let buf = v.render(Viewport::new(1100, 700, 1., ColorScheme::Light));
        assert!(buf.chunks_exact(4).any(|p| p[2] > 180 && p[0] < 70));
        if let Ok(file) = std::env::var("ORBE_PREVIEW") {
            image::save_buffer(file, &buf, 1100, 700, image::ColorType::Rgba8).unwrap()
        }
    }
}

#[cfg(test)]
mod ipc_tests {
    use super::*;
    fn frame(ctx: &Context, v: &mut View, events: Vec<Event>) {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1100., 700.));
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    v.show(ui, area, 1., false, true);
                });
            },
        );
    }
    fn wait(v: &mut View, expect: &str) {
        for _ in 0..250 {
            v.poll_script();
            let el = v.doc.query_selector("#counter").unwrap().unwrap();
            if v.doc.get_node(el).unwrap().text_content() == expect {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("Resposta não recebida: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn worker_to_real_click() {
        let ctx = Context::default();
        let net = Network::new();
        let mut v = View::new(&ctx, &net, crate::net::DEMO, include_str!("demo.txt"));
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        wait(&mut v, "Resultado: 42");
        frame(&ctx, &mut v, vec![]);
        let el = v.doc.query_selector("#add").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(el).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut v,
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
        wait(&mut v, "Resultado: 43");
        let buf = v.render(Viewport::new(1100, 700, 1., ColorScheme::Light));
        if let Ok(file) = std::env::var("ORBE_CLICK_PREVIEW") {
            image::save_buffer(file, &buf, 1100, 700, image::ColorType::Rgba8).unwrap()
        }
        v.toggle_script(&ctx, &net).unwrap();
        assert!(!v.scripting());
    }
    #[test]
    fn policy() {
        let ctx = Context::default();
        let net = Network::new();
        for (s,allowed) in [
   ("<script>document.title='test'</script>",false),
   ("<meta http-equiv='Content-Security-Policy' content=\"script-src 'none'\"><script>document.title='test'</script>",true),
   ("<script src='https://other.test/test.js'></script>",true),
   ("<script type='application/json'>{}</script>",true)]{
     let mut v=View::new(&ctx,&net,"https://example.org/",s);v.scripts_allowed=allowed;
     assert!(v.toggle_script(&ctx,&net).is_err());assert!(!v.scripting())
   }
    }
}

#[cfg(all(test, target_os = "linux", feature = "site-tests"))]
impl View {
    pub fn typed(&self, selector: &str) -> Option<String> {
        let id = self.doc.query_selector(selector).ok()??;
        Some(
            self.doc
                .get_node(id)?
                .element_data()?
                .text_input_data()?
                .editor
                .raw_text()
                .to_string(),
        )
    }
    pub fn scroll_y(&self) -> f64 {
        self.doc.viewport_scroll().y as f64
    }
    pub fn count_nodes(&self, selector: &str) -> usize {
        self.doc
            .query_selector_all(selector)
            .map(|nodes| nodes.len())
            .unwrap_or(0)
    }
    pub fn hit_target(&self, selector: &str, expected: Option<&str>) -> Option<Pos2> {
        for id in self
            .doc
            .query_selector_all(selector)
            .ok()?
            .into_iter()
            .take(400)
        {
            let Some(r) = self.doc.get_client_bounding_rect(id) else {
                continue;
            };
            let p = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            if p.x > 0. && p.y > 1. && p.x < 1439. && p.y < 770. && r.width > 0. && r.height > 0. {
                if let Some(url) = expected {
                    if self.link(p).as_deref() != Some(url) {
                        continue;
                    }
                }
                return Some(p);
            }
        }
        None
    }
}
