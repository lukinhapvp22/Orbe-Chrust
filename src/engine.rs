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
    collections::HashMap,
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
enum PendingAction {
    Navigation(Follow),
    SubmitClick { form: blitz_traits::NodeId, submitter: blitz_traits::NodeId },
    SubmitEvent { form: blitz_traits::NodeId, submitter: Option<blitz_traits::NodeId> },
}
struct Navigator {
    send: Sender<Follow>,
    target_override: Arc<std::sync::Mutex<Option<NavigationTarget>>>,
}
impl NavigationProvider for Navigator {
    fn navigate_to(&self, mut options: NavigationOptions) {
        if let Ok(mut target) = self.target_override.lock() {
            if let Some(target) = target.take() { options.target = target; }
        }
        let cmd = if options.method.as_str() == "GET" {
            Follow::Url(
                options.url.to_string(),
                options.target == NavigationTarget::Blank,
            )
        } else {
            Follow::Blocked
        };
        let _ = self.send.send(cmd);
    }
}
pub struct View {
    pub find: crate::find::Search,
    pub scripts_allowed: bool,
    script: Option<crate::bridge::Bridge>,
    pending_navigation: HashMap<u64, PendingAction>,
    focused_edit: Option<(blitz_traits::NodeId, String, bool)>,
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
    navigation_target: Arc<std::sync::Mutex<Option<NavigationTarget>>>,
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
    fn submit_form(&mut self, form: blitz_traits::NodeId, submitter: blitz_traits::NodeId) {
        let target = self.doc.get_node(submitter).and_then(|node| node.attr("formtarget".into()))
            .or_else(|| self.doc.get_node(form).and_then(|node| node.attr("target".into())))
            .unwrap_or_default();
        if let Ok(mut override_target) = self.navigation_target.lock() {
            *override_target = Some(NavigationTarget::from_attr(target));
        }
        self.doc.submit_form(form, submitter);
        if let Ok(mut override_target) = self.navigation_target.lock() { *override_target = None; }
    }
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
        let navigation_target = Arc::new(std::sync::Mutex::new(None));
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
            navigation_provider: Some(Arc::new(Navigator { send: send.clone(), target_override: navigation_target.clone() })),
            ..Default::default()
        };
        let doc = HtmlDocument::from_html(text, config);
        let anchor = base.fragment().map(str::to_string);
        Self {
            find: Default::default(),
            scripts_allowed: false,
            script: None,
            pending_navigation: HashMap::new(),
            focused_edit: None,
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
            navigation_target,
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
            self.pending_navigation.clear();
            self.focused_edit = None;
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
        let script = self.script.as_ref()?;
        let update = script.poll(&mut self.doc)?;
        if let Some((id, initial, false)) = &mut self.focused_edit {
            if let Some(input) = self.doc.get_node(*id).and_then(|node| node.element_data())
                .and_then(|element| element.text_input_data()) {
                *initial = input.editor.raw_text().to_owned();
            }
        }
        if let Some((sequence, prevented, submission)) = script.take_outcome() {
            if let Some(action) = self.pending_navigation.remove(&sequence) {
                if !prevented {
                    match action {
                        PendingAction::Navigation(follow) => {
                            let _ = self.send.send(follow);
                        }
                        PendingAction::SubmitClick { form, submitter } => {
                            if let Some((submitted_form, submitted_by, canceled)) = submission {
                                if !canceled { self.submit_form(submitted_form, submitted_by.unwrap_or(submitted_form)); }
                            } else if let Some(next) = script.submit(&self.doc, form, Some(submitter)) {
                                self.pending_navigation.insert(next, PendingAction::SubmitEvent { form, submitter: Some(submitter) });
                            } else {
                                self.submit_form(form, submitter);
                            }
                        }
                        PendingAction::SubmitEvent { form, submitter } => {
                            if let Some((submitted_form, submitted_by, canceled)) = submission {
                                if !canceled { self.submit_form(submitted_form, submitted_by.unwrap_or(submitted_form)); }
                            } else {
                                self.submit_form(form, submitter.unwrap_or(form));
                            }
                        }
                    }
                }
            } else if !prevented {
                if let Some((form, submitter, canceled)) = submission {
                    if !canceled { self.submit_form(form, submitter.unwrap_or(form)); }
                }
            }
        }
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
                self.pending_navigation.clear();
                self.focused_edit = None;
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
    fn focused_text(&self) -> Option<(blitz_traits::NodeId, String)> {
        let id = self.doc.get_focussed_node_id()?;
        let input = self.doc.get_node(id)?.element_data()?.text_input_data()?;
        Some((id, input.editor.raw_text().to_owned()))
    }
    fn commit_focused_input(&mut self) {
        let Some((id, value)) = self.focused_text() else { return };
        let is_input = self.doc.get_node(id).and_then(|node| node.element_data())
            .is_some_and(|element| &*element.name.local == "input");
        if !is_input { return; }
        if let Some((tracked, initial, dirty)) = &mut self.focused_edit {
            if *tracked == id && *dirty {
                if *initial != value {
                    if let Some(script) = &self.script { script.change(&self.doc, id); }
                }
                *initial = value;
                *dirty = false;
            }
        }
    }
    fn emit(&mut self, data: UiEventData) {
        if self.script.is_some() && self.focused_edit.is_none() {
            self.focused_edit = self.focused_text().map(|(id, value)| (id, value, false));
        }
        let time = self.time();
        self.doc.handle_ui_event(UiEvent::new(data, time));
        if self.script.is_some() {
            let focused = self.focused_text();
            if self.focused_edit.as_ref().map(|(id, _, _)| *id) != focused.as_ref().map(|(id, _)| *id) {
                if let Some((id, initial, true)) = self.focused_edit.take() {
                    let current = self.doc.get_node(id).and_then(|node| node.element_data())
                        .and_then(|element| element.text_input_data())
                        .map(|input| input.editor.raw_text().to_owned());
                    if current.as_deref().is_some_and(|value| value != initial) {
                        if let Some(script) = &self.script { script.change(&self.doc, id); }
                    }
                }
                self.focused_edit = focused.map(|(id, value)| (id, value, false));
            }
        }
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
    fn submit_target(&self, p: Pos2) -> Option<(blitz_traits::NodeId, blitz_traits::NodeId)> {
        let mut node = self.doc.get_node(self.doc.element_from_point(p.x, p.y)?)?;
        loop {
            if node.element_data().is_some_and(|element| element.is_submit_button()) {
                return self.form_owner(node.id).map(|form| (form, node.id));
            }
            node = node.parent_node()?;
        }
    }
    fn form_owner(&self, id: blitz_traits::NodeId) -> Option<blitz_traits::NodeId> {
        let node = self.doc.get_node(id)?;
        if let Some(name) = node.attr("form".into()) {
            if name.is_empty() { return None; }
            return self.doc.get_element_by_id(name).filter(|form_id| {
                self.doc.get_node(*form_id).and_then(|form| form.element_data())
                    .is_some_and(|element| &*element.name.local == "form")
            });
        }
        let mut ancestor = node.parent_node();
        while let Some(parent) = ancestor {
            if parent.element_data().is_some_and(|element| &*element.name.local == "form") {
                return Some(parent.id);
            }
            ancestor = parent.parent_node();
        }
        None
    }
    fn default_submit_button(&self, form: blitz_traits::NodeId) -> Option<blitz_traits::NodeId> {
        self.doc.query_selector_all("button, input").ok()?.into_iter().find(|id| {
            self.doc.get_node(*id).and_then(|node| node.element_data())
                .is_some_and(|element| element.is_submit_button()) && self.form_owner(*id) == Some(form)
        })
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
            let implicit_submit = if self.script.is_some() && matches!(&e, Event::Key {
                key: EKey::Enter, pressed: true, modifiers, ..
            } if !modifiers.command && !modifiers.alt) {
                self.doc.get_focussed_node_id().and_then(|id| {
                    let element = self.doc.get_node(id)?.element_data()?;
                    if &*element.name.local != "input" || element.text_input_data().is_none() { return None; }
                    self.form_owner(id)
                })
            } else { None };
            let mut previous = Vec::new();
            if implicit_submit.is_some() {
                while let Ok(follow) = self.rx.try_recv() { previous.push(follow); }
            }
            let before = self.script.as_ref().and_then(|_| {
                let id = self.doc.get_focussed_node_id()?;
                let input = self.doc.get_node(id)?.element_data()?.text_input_data()?;
                Some((id, input.editor.raw_text().to_owned()))
            });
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
                    if key == EKey::Enter { self.commit_focused_input(); }
                    self.key(K::Named(k), None, m.shift)
                }
                _ => {}
            }
            if let Some(form) = implicit_submit {
                let follow = self.rx.try_recv().ok();
                if let Some(button) = self.default_submit_button(form) {
                    if !crate::bridge::disabled_for_click(&self.doc, button) {
                        if let Some(sequence) = self.script.as_ref().and_then(|script| script.click(&self.doc, button)) {
                            self.pending_navigation.insert(sequence, PendingAction::SubmitClick { form, submitter: button });
                        } else if let Some(sequence) = self.script.as_ref().and_then(|script| script.submit(&self.doc, form, Some(button))) {
                            self.pending_navigation.insert(sequence, PendingAction::SubmitEvent { form, submitter: Some(button) });
                        }
                    }
                } else if let Some(follow) = follow {
                    if let Some(sequence) = self.script.as_ref().and_then(|script| script.submit(&self.doc, form, None)) {
                        self.pending_navigation.insert(sequence, PendingAction::SubmitEvent { form, submitter: None });
                    } else {
                        let _ = self.send.send(follow);
                    }
                }
                for follow in previous { let _ = self.send.send(follow); }
            }
            if let Some((id, old)) = before {
                let changed = self.doc.get_focussed_node_id() == Some(id)
                    && self.doc.get_node(id).and_then(|node| node.element_data())
                        .and_then(|element| element.text_input_data())
                        .is_some_and(|input| input.editor.raw_text() != old);
                if changed {
                    if let Some((tracked, _, dirty)) = &mut self.focused_edit {
                        if *tracked == id { *dirty = true; }
                    }
                    if let Some(script) = &self.script {
                        script.input(&self.doc, id);
                    }
                }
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
                if let Some(url) = link.clone().filter(|_| middle || ctrl && press) {
                    let _ = self.send.send(Follow::Url(url, true));
                } else if press {
                    self.drag = true;
                    self.emit(UiEventData::PointerDown(self.pointer(p, true)))
                }
                if release && self.drag {
                    self.drag = false;
                    let submit = if self.script.is_some() && resp.clicked() { self.submit_target(p) } else { None };
                    let intercept = self.script.is_some() && resp.clicked() && (link.is_some() || submit.is_some());
                    let mut previous = Vec::new();
                    if intercept {
                        while let Ok(follow) = self.rx.try_recv() { previous.push(follow); }
                    }
                    self.emit(UiEventData::PointerUp(self.pointer(p, false)));
                    if resp.clicked() {
                        let follow = if intercept { self.rx.try_recv().ok() } else { None };
                        if let (Some(script), Some(id)) =
                            (&self.script, self.doc.element_from_point(p.x, p.y))
                        {
                            let sequence = script.click(&self.doc, id);
                            if let Some(follow) = follow {
                                let matches_link = matches!((&follow, &link), (Follow::Url(url, _), Some(link)) if url == link);
                                if let Some(sequence) = sequence.filter(|_| matches_link || submit.is_some()) {
                                    let action = if let Some((form, submitter)) = submit {
                                        PendingAction::SubmitClick { form, submitter }
                                    } else { PendingAction::Navigation(follow) };
                                    self.pending_navigation.insert(sequence, action);
                                } else {
                                    let _ = self.send.send(follow);
                                }
                            }
                        } else if let Some(follow) = follow {
                            let _ = self.send.send(follow);
                        }
                    }
                    for follow in previous { let _ = self.send.send(follow); }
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
    fn explicit_invalid_form_owner_does_not_fall_back_to_ancestor() {
        let v = View::new(&Context::default(), &Network::new(), "https://example.org/",
            "<form id=outer><input id=ordinary><button id=invalid form=missing></button><button id=empty form=''></button><button id=moved form=other></button></form><form id=other></form>");
        let id = |selector| v.doc.query_selector(selector).unwrap().unwrap();
        assert_eq!(v.form_owner(id("#ordinary")), Some(id("#outer")));
        assert_eq!(v.form_owner(id("#invalid")), None);
        assert_eq!(v.form_owner(id("#empty")), None);
        assert_eq!(v.form_owner(id("#moved")), Some(id("#other")));
    }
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
    fn frame_outcome(ctx: &Context, v: &mut View, events: Vec<Event>) -> Option<Follow> {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1100., 700.));
        let mut follow = None;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    follow = v.show(ui, area, 1., false, true);
                });
            },
        );
        follow
    }
    fn frame(ctx: &Context, v: &mut View, events: Vec<Event>) {
        let _ = frame_outcome(ctx, v, events);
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
    fn timers_run_without_user_interaction_and_clear_interval() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<div id=counter>waiting</div><script>
            const cancelled = setTimeout(() => document.getElementById('counter').textContent = 'wrong', 5);
            clearInterval(cancelled);
            const signal = AbortSignal.any([new AbortController().signal, AbortSignal.timeout(5)]);
            let count = 0;
            const id = setInterval(() => {
                if (++count === 2) {
                    clearTimeout(id);
                    const order = [];
                    queueMicrotask(() => order.push('microtask'));
                    Promise.resolve().then(() => order.push('promise'));
                    queueMicrotask(() => document.getElementById('counter').textContent = 'done:' + count + ':' +
                        (signal.aborted && signal.reason instanceof DOMException && signal.reason.code === DOMException.TIMEOUT_ERR ? signal.reason.name : 'pending') + ':' + order.join(','));
                }
            }, 15);
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        wait(&mut v, "done:2:TimeoutError:microtask,promise");
        std::thread::sleep(Duration::from_millis(50));
        for _ in 0..10 { v.poll_script(); std::thread::sleep(Duration::from_millis(5)); }
        let counter = v.doc.query_selector("#counter").unwrap().unwrap();
        assert_eq!(v.doc.get_node(counter).unwrap().text_content(), "done:2:TimeoutError:microtask,promise");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn timer_sees_user_edits_and_updates_input_value() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}input{display:block;width:160px;height:35px}</style>
            <input id=field><div id=counter>waiting</div><script>
            setTimeout(() => {
                const field = document.getElementById('field'); field.value += '!';
                document.getElementById('counter').textContent = field.value;
            }, 800);
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#field").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        frame(&ctx, &mut v, vec![Event::Text("hello".into())]);
        wait(&mut v, "hello!");
        let input = v.doc.get_node(id).unwrap().element_data().unwrap().text_input_data().unwrap();
        assert_eq!(input.editor.raw_text(), "hello!");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn abort_controller_removes_click_listener_from_page() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}button{display:block;width:100px;height:35px}</style>
            <button id=trigger>Update</button><div id=counter>waiting</div><script>
            const button = document.getElementById('trigger'), controller = new AbortController();
            let calls = 0, clicks = 0;
            button.addEventListener('click', () => calls++, {signal: controller.signal});
            button.addEventListener('click', () => {
                controller.abort(); document.getElementById('counter').textContent = calls + ':' + (++clicks) + ':' + controller.signal.aborted;
            });
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#trigger").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for expected in ["1:1:true", "1:2:true"] {
            for pressed in [true, false] {
                frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
            }
            wait(&mut v, expected);
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn page_dispatches_custom_event_during_real_click() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}button{display:block;width:100px;height:35px}</style>
            <button id=trigger>Update</button><div id=counter>waiting</div><script>
            const button = document.getElementById('trigger');
            document.addEventListener('cart-update', e => {
                document.getElementById('counter').textContent = e.target.id + ':' + e.detail.count + ':' + e.isTrusted;
            });
            button.addEventListener('click', () => button.dispatchEvent(new CustomEvent('cart-update', {bubbles:true, detail:{count:3}})));
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#trigger").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        wait(&mut v, "trigger:3:false");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn canceled_radio_click_restores_rendered_group() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}input{display:block;width:30px;height:30px}</style>
            <form><input type=radio id=red name=color value=red checked>
            <input type=radio id=blue name=color value=blue></form><script>
            const blue = document.getElementById('blue');
            blue.onclick = e => { if (!blue.checked) throw Error('activation'); e.preventDefault(); document.title = 'done'; };
            blue.oninput = () => { throw Error('unexpected input'); };
            blue.onchange = () => { throw Error('unexpected change'); };
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        let red = v.doc.query_selector("#red").unwrap().unwrap();
        let blue = v.doc.query_selector("#blue").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(blue).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("done") {
                assert_eq!(v.doc.get_node(red).unwrap().element_data().unwrap().checkbox_input_checked(), Some(true));
                assert_eq!(v.doc.get_node(blue).unwrap().element_data().unwrap().checkbox_input_checked(), Some(false));
                assert_eq!(v.doc.query_selector("#red:checked").unwrap(), Some(red));
                assert_eq!(v.doc.query_selector("#blue:checked").unwrap(), None);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Grupo de rádio não restaurado: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn direct_checked_assignment_updates_radio_group_in_renderer() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=main>
            <input type=radio id=red name=color value=red checked>
            <input type=radio id=blue name=color value=blue>
            </form><script>
            const red = document.getElementById('red'), blue = document.getElementById('blue');
            blue.checked = true;
            if (red.checked || !blue.checked) throw Error('group');
            document.title = 'done';
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("done") {
                let red = v.doc.query_selector("#red").unwrap().unwrap();
                let blue = v.doc.query_selector("#blue").unwrap().unwrap();
                assert_eq!(v.doc.get_node(red).unwrap().element_data().unwrap().checkbox_input_checked(), Some(false));
                assert_eq!(v.doc.get_node(blue).unwrap().element_data().unwrap().checkbox_input_checked(), Some(true));
                assert_eq!(v.doc.query_selector("#red:checked").unwrap(), None);
                assert_eq!(v.doc.query_selector("#blue:checked").unwrap(), Some(blue));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Grupo de rádio não sincronizado: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn radio_node_list_selection_updates_rendered_controls() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=main>
            <input type=radio id=red name=color value=red checked>
            <input type=radio id=blue name=color value=blue>
            </form><script>
            const radios = document.forms.main.elements.namedItem('color');
            if (radios.length !== 2 || radios.value !== 'red') throw Error('initial');
            radios.value = 'blue';
            if (radios.value !== 'blue') throw Error('selected');
            document.title = 'done';
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("done") {
                let red = v.doc.query_selector("#red").unwrap().unwrap();
                let blue = v.doc.query_selector("#blue").unwrap().unwrap();
                assert_eq!(v.doc.get_node(red).unwrap().element_data().unwrap().checkbox_input_checked(), Some(false));
                assert_eq!(v.doc.get_node(blue).unwrap().element_data().unwrap().checkbox_input_checked(), Some(true));
                assert_eq!(v.doc.query_selector("#blue:checked").unwrap(), Some(blue));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Seleção de rádio não sincronizada: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn form_collections_reflect_controls_and_update_renderer() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=main><input id=first name=query><input id=invalid form=missing></form>
            <input id=external form=main><script>
            const form = document.forms.main, fields = form.elements, invalid = document.getElementById('invalid');
            if (fields.length !== 2 || fields.namedItem('query').id !== 'first' || invalid.form !== null) throw Error('initial');
            invalid.removeAttribute('form');
            if (fields.length !== 3 || invalid.form !== form || fields[1] !== invalid) throw Error('live');
            fields.namedItem('query').value = 'updated'; document.title = 'done';
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("done") {
                let first = v.doc.query_selector("#first").unwrap().unwrap();
                let invalid = v.doc.query_selector("#invalid").unwrap().unwrap();
                assert_eq!(v.doc.get_node(first).unwrap().element_data().unwrap().text_input_data().unwrap().editor.raw_text(), "updated");
                assert_eq!(v.doc.get_node(invalid).unwrap().attr("form".into()), None);
                assert_eq!(v.form_owner(invalid), v.doc.query_selector("#main").unwrap());
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Coleção de formulário não sincronizada: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn page_script_reads_and_updates_search_parameters() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<div id=counter>waiting</div><script>
            const params = new URLSearchParams(location.search);
            if (params.get('q') !== 'hello world' || params.getAll('tag').join(',') !== 'a,b') throw Error('query');
            params.set('q', 'olá mundo'); params.append('page', '2');
            if (!URL.canParse('../next', location.href) || URL.canParse('/relative')) throw Error('canParse');
            const link = URL.parse('../next', location.href); link.searchParams.set('k', 'a b');
            const counter = document.getElementById('counter');
            counter.dataset.url = link.href; counter.textContent = params.toString();
        </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/?q=hello+world&tag=a&tag=b", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        wait(&mut v, "q=ol%C3%A1+mundo&tag=a&tag=b&page=2");
        let counter = v.doc.query_selector("#counter").unwrap().unwrap();
        assert_eq!(v.doc.get_node(counter).unwrap().attr("data-url".into()), Some("https://example.org/next?k=a+b"));
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn dataset_changes_reach_renderer_and_selectors() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<div id=item data-old=before></div><script>
            const item = document.getElementById('item');
            if (item.dataset.old !== 'before' || item.getAttributeNames().join(',') !== 'id,data-old') throw Error('initial dataset');
            delete item.dataset.old; item.dataset.userId = '42';
            if (!item.hasAttributes() || item.getAttributeNames().join(',') !== 'id,data-user-id') throw Error('attributes');
            const active = document.getElementsByClassName('active');
            if (active.length !== 0) throw Error('initial collection');
            item.classList.value = 'ready pending';
            if (item.classList.length !== 2 || [...item.classList].join(',') !== 'ready,pending') throw Error('classList');
            item.classList.replace('pending', 'active');
            if (active.length !== 1 || active[0] !== item || active.item(0) !== item) throw Error('live collection');
            document.title = 'updated';
        </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("updated") {
                let id = v.doc.query_selector("#item.ready.active[data-user-id='42']").unwrap().unwrap();
                let item = v.doc.get_node(id).unwrap();
                assert_eq!(item.attr("data-user-id".into()), Some("42"));
                assert_eq!(item.attr("data-old".into()), None);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Dataset não sincronizado: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn empty_id_and_class_properties_create_rendered_attributes() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<div id=target><span></span></div><script>
            const span = document.querySelector('span'); span.id = ''; span.className = '';
            document.title = 'updated';
        </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("updated") {
                let id = v.doc.query_selector("#target span[id][class]").unwrap().unwrap();
                let span = v.doc.get_node(id).unwrap();
                assert_eq!(span.attr("id".into()), Some(""));
                assert_eq!(span.attr("class".into()), Some(""));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Atributos vazios não sincronizados: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn reflected_string_properties_reach_renderer() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<input id=field name=old><label id=label></label><script>
            const field = document.getElementById('field');
            field.name = 'contact'; field.placeholder = 'Email'; field.title = 'Address';
            field.toggleAttribute('disabled', true);
            document.getElementById('label').htmlFor = 'field';
            document.title = 'updated';
        </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("updated") {
                let field = v.doc.get_node(v.doc.query_selector("#field").unwrap().unwrap()).unwrap();
                assert_eq!(field.attr("name".into()), Some("contact"));
                assert_eq!(field.attr("placeholder".into()), Some("Email"));
                assert_eq!(field.attr("title".into()), Some("Address"));
                assert_eq!(field.attr("disabled".into()), Some(""));
                let label = v.doc.get_node(v.doc.query_selector("#label").unwrap().unwrap()).unwrap();
                assert_eq!(label.attr("for".into()), Some("field"));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Atributos não sincronizados: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn default_checked_changes_preserve_dirty_live_state() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"
            <input id=dirty type=checkbox checked><input id=clean type=checkbox><input id=dirty-unchecked type=checkbox>
            <script>
                const dirty = document.getElementById('dirty'), clean = document.getElementById('clean'), unchecked = document.getElementById('dirty-unchecked');
                dirty.checked = true; dirty.defaultChecked = false;
                clean.defaultChecked = true;
                unchecked.checked = false; unchecked.setAttribute('checked', 'true');
                if (!dirty.checked || dirty.defaultChecked || !clean.checked || !clean.defaultChecked || unchecked.checked || !unchecked.defaultChecked) throw Error('checked');
                document.title = 'updated';
            </script>
        "#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        frame(&ctx, &mut v, vec![]);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("updated") {
                let dirty = v.doc.query_selector("#dirty").unwrap().unwrap();
                let clean = v.doc.query_selector("#clean").unwrap().unwrap();
                let unchecked = v.doc.query_selector("#dirty-unchecked").unwrap().unwrap();
                let dirty_node = v.doc.get_node(dirty).unwrap();
                let clean_node = v.doc.get_node(clean).unwrap();
                assert_eq!(dirty_node.attr("checked".into()), None);
                assert_eq!(dirty_node.element_data().unwrap().checkbox_input_checked(), Some(true));
                assert!(clean_node.attr("checked".into()).is_some());
                assert_eq!(clean_node.element_data().unwrap().checkbox_input_checked(), Some(true));
                let unchecked_node = v.doc.get_node(unchecked).unwrap();
                assert_eq!(unchecked_node.attr("checked".into()), Some("true"));
                assert_eq!(unchecked_node.element_data().unwrap().checkbox_input_checked(), Some(false));
                assert_eq!(v.doc.query_selector("#dirty:checked").unwrap(), Some(dirty));
                assert_eq!(v.doc.query_selector("#clean:checked").unwrap(), Some(clean));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Estados padrão e atual não sincronizados: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn canceled_checkbox_click_restores_checked_state() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}input{display:block;width:30px;height:30px}</style>
            <input id=box type=checkbox><script>
            const box = document.getElementById('box'); let clicks = 0;
            box.onclick = e => { if (!box.checked) throw Error('activation'); e.preventDefault(); document.title = String(++clicks); };
            box.oninput = () => { document.title = 'unexpected input'; };
            box.onchange = () => { document.title = 'unexpected change'; };
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#box").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for expected in ["1", "2"] {
            for pressed in [true, false] {
                frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
            }
            let mut received = false;
            for _ in 0..250 {
                if v.poll_script().as_deref() == Some(expected) { received = true; break; }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(received, "Clique cancelado não processado: {}", v.status);
            assert_eq!(v.doc.get_node(id).unwrap().element_data().unwrap().checkbox_input_checked(), Some(false));
            assert_eq!(v.doc.query_selector("#box:checked").unwrap(), None);
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn checkbox_click_and_script_checked_state_are_synchronized() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"
            <style>body{margin:0}input{display:block;width:30px;height:30px}</style>
            <input id=box type=checkbox><input id=other type=checkbox>
            <script>
                const box = document.getElementById('box'), other = document.getElementById('other');
                const order = [];
                box.addEventListener('click', () => {
                    if (!box.checked || box.value !== 'on' || other.checked) throw Error('checked');
                    other.checked = true; order.push('click');
                });
                box.oninput = event => { if (!event.bubbles || event.cancelable || !box.checked) throw Error('input'); order.push('input'); };
                document.addEventListener('change', event => {
                    if (event.target !== box || !event.bubbles || event.cancelable || order.join(',') !== 'click,input') throw Error('change');
                    document.title = 'updated';
                });
            </script>
        "#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#box").unwrap().unwrap();
        let other = v.doc.query_selector("#other").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            assert!(frame_outcome(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]).is_none());
        }
        for _ in 0..250 {
            if v.poll_script().as_deref() == Some("updated") {
                assert_eq!(v.doc.get_node(id).unwrap().element_data().unwrap().checkbox_input_checked(), Some(true));
                assert_eq!(v.doc.get_node(other).unwrap().element_data().unwrap().checkbox_input_checked(), Some(true));
                assert_eq!(v.doc.query_selector("#other:checked").unwrap(), Some(other));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Estado do checkbox não sincronizado: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn enter_activates_default_submit_button_and_respects_disabled() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"
            <style>body{margin:0}input,button{display:block;width:160px;height:35px}</style>
            <form id=cancel-form action=/cancel><input id=cancel-field type=text name=q><button id=cancel-button>Cancel</button></form>
            <form id=disabled-form action=/disabled><input id=disabled-field type=text name=q><button id=disabled-button disabled>Disabled</button><button id=second-button>Second</button></form>
            <form id=allow-form action=/allowed><input id=allow-field type=text name=q value=before><input type=text name=other value=two><button id=allow-button name=send value=go>Allow</button></form>
            <script>
                document.getElementById('cancel-button').addEventListener('click', e => {e.preventDefault(); document.title='click-canceled';});
                document.getElementById('cancel-form').addEventListener('submit', () => {document.title='unexpected-submit';});
                document.getElementById('disabled-button').addEventListener('click', () => {document.title='unexpected-disabled';});
                document.getElementById('second-button').addEventListener('click', () => {document.title='unexpected-second';});
                document.getElementById('allow-button').addEventListener('click', () => {document.title='button-clicked';});
                document.getElementById('allow-form').addEventListener('submit', e => {
                    if (e.submitter !== document.getElementById('allow-button')) {e.preventDefault();throw Error('submitter');}
                    document.getElementById('allow-field').value='after'; document.title='allowed';
                });
            </script>
        "#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        for (selector, expected_title, expected_url) in [
            ("#cancel-field", Some("click-canceled"), None),
            ("#disabled-field", None, None),
            ("#allow-field", Some("allowed"), Some("https://example.org/allowed?q=after&other=two&send=go")),
        ] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            for pressed in [true, false] {
                assert!(frame_outcome(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]).is_none());
            }
            assert!(frame_outcome(&ctx, &mut v, vec![Event::Key {
                key: EKey::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
            }]).is_none());
            if expected_title.is_some() { assert_eq!(v.pending_navigation.len(), 1); }
            else { assert!(v.pending_navigation.is_empty()); }
            let mut result_title = None;
            let mut followed = None;
            for _ in 0..300 {
                if let Some(value) = v.poll_script() { result_title = Some(value); }
                if let Some(follow) = frame_outcome(&ctx, &mut v, vec![]) { followed = Some(follow); }
                if expected_title.is_some() && v.pending_navigation.is_empty() { break; }
                if expected_title.is_none() && result_title.is_some() { break; }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(v.pending_navigation.is_empty());
            assert_eq!(result_title.as_deref(), expected_title);
            match expected_url {
                Some(expected) => assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == expected)),
                None => assert!(followed.is_none()),
            }
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn enter_submit_can_be_canceled_or_continue_after_handler() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"
            <style>body{margin:0}input{display:block;width:160px;height:40px}</style>
            <form id=blocked action=/blocked><input id=block-field type=text name=q value=before></form>
            <form id=allowed action=/allowed><input id=allow-field type=text name=q value=before></form>
            <script>
                document.getElementById('blocked').addEventListener('submit', e => {
                    if (e.submitter !== null) throw Error('submitter');
                    e.preventDefault(); document.title='keyboard-canceled';
                });
                document.getElementById('allowed').addEventListener('submit', e => {
                    if (e.submitter !== null) { e.preventDefault(); throw Error('submitter'); }
                    document.getElementById('allow-field').value='after'; document.title='keyboard-allowed';
                });
            </script>
        "#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        for (selector, title, expected_url) in [
            ("#block-field", "keyboard-canceled", None),
            ("#allow-field", "keyboard-allowed", Some("https://example.org/allowed?q=after")),
        ] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            for pressed in [true, false] {
                assert!(frame_outcome(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]).is_none());
            }
            let follow = frame_outcome(&ctx, &mut v, vec![Event::Key {
                key: EKey::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
            }]);
            assert!(follow.is_none(), "submission occurred before JavaScript finished");
            assert_eq!(v.pending_navigation.len(), 1, "keyboard submission was not deferred");
            let mut result_title = None;
            let mut followed = None;
            for _ in 0..300 {
                if let Some(value) = v.poll_script() { result_title = Some(value); }
                if let Some(follow) = frame_outcome(&ctx, &mut v, vec![]) { followed = Some(follow); }
                if v.pending_navigation.is_empty() { break; }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(v.pending_navigation.is_empty(), "submission response did not arrive");
            assert_eq!(result_title.as_deref(), Some(title));
            match expected_url {
                Some(expected) => assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == expected)),
                None => assert!(followed.is_none(), "canceled submission navigated"),
            }
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn form_click_and_submit_can_cancel_default_navigation() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"
            <style>body{margin:0}button{display:block;width:160px;height:50px}</style>
            <form id=fclick action=/click><button id=click>Click</button></form>
            <form id=fsubmit action=/submit><button id=submit>Submit</button></form>
            <form id=fallow action=/allowed><input name=q id=field value=before><button id=allow>Allow</button></form>
            <script>
                document.getElementById('click').addEventListener('click', e => { e.preventDefault(); document.title='click-canceled'; });
                document.getElementById('fclick').onsubmit = () => { document.title='unexpected-submit'; };
                document.getElementById('fsubmit').addEventListener('submit', e => { e.preventDefault(); document.title='submit-canceled'; });
                document.getElementById('fallow').addEventListener('submit', e => {
                    if (e.submitter !== document.getElementById('allow')) { e.preventDefault(); throw Error('submitter'); }
                    document.getElementById('field').value='after'; document.title='allowed';
                });
            </script>
        "#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        for (selector, title, expected_url) in [
            ("#click", "click-canceled", None),
            ("#submit", "submit-canceled", None),
            ("#allow", "allowed", Some("https://example.org/allowed?q=after")),
        ] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            for pressed in [true, false] {
                let follow = frame_outcome(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
                assert!(follow.is_none(), "submission occurred before JavaScript finished");
            }
            assert_eq!(v.pending_navigation.len(), 1, "submission was not deferred");
            let mut result_title = None;
            let mut followed = None;
            for _ in 0..300 {
                if let Some(value) = v.poll_script() { result_title = Some(value); }
                if let Some(follow) = frame_outcome(&ctx, &mut v, vec![]) { followed = Some(follow); }
                if v.pending_navigation.is_empty() { break; }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(v.pending_navigation.is_empty(), "submission response did not arrive");
            assert_eq!(result_title.as_deref(), Some(title));
            match expected_url {
                Some(expected) => assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == expected)),
                None => assert!(followed.is_none(), "canceled submission navigated"),
            }
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn request_submit_api_uses_host_navigation() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=form action=/request-submit><input name=q value=hello><button id=send type=submit name=source value=script></button></form>
            <script>
                const form = document.getElementById('form'), button = document.getElementById('send');
                form.addEventListener('submit', event => {
                    if (event.submitter !== button) { event.preventDefault(); throw Error('submitter'); }
                    document.title = 'submitted';
                });
                form.requestSubmit(button);
            </script>"#;
        let mut view = View::new(&ctx, &net, "https://example.org/", html);
        view.scripts_allowed = true;
        view.toggle_script(&ctx, &net).unwrap();
        let mut title = None;
        let mut followed = None;
        for _ in 0..300 {
            if let Some(next_title) = view.poll_script() { title = Some(next_title); }
            if let Some(next) = frame_outcome(&ctx, &mut view, vec![]) { followed = Some(next); }
            if view.pending_navigation.is_empty() && followed.is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(title.as_deref(), Some("submitted"));
        assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == "https://example.org/request-submit?q=hello&source=script"));
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn submitter_properties_override_form_action_and_method() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=form action=/ignored method=post><input name=q value=hello><button id=send type=submit name=source value=script></button></form>
            <script>
                const form = document.getElementById('form'), button = document.getElementById('send');
                if (button.formAction !== 'https://example.org/ignored' || button.formMethod !== 'post' || button.formEnctype !== 'application/x-www-form-urlencoded') throw Error('submitter defaults');
                button.formAction = '/from-button'; button.formMethod = 'get'; button.formEnctype = 'text/plain'; button.formTarget = '_blank';
                if (button.formAction !== 'https://example.org/from-button' || button.formMethod !== 'get' || button.formEnctype !== 'text/plain' || button.formTarget !== '_blank') throw Error('submitter reflection');
                form.requestSubmit(button);
            </script>"#;
        let mut view = View::new(&ctx, &net, "https://example.org/", html);
        view.scripts_allowed = true;
        view.toggle_script(&ctx, &net).unwrap();
        let mut followed = None;
        for _ in 0..300 {
            view.poll_script();
            if let Some(next) = frame_outcome(&ctx, &mut view, vec![]) { followed = Some(next); }
            if followed.is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(followed, Some(Follow::Url(ref url, true)) if url == "https://example.org/from-button?q=hello&source=script"));
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn canceled_request_submit_api_does_not_navigate() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=form action=/should-not-open><input name=q value=hello><button id=send type=submit></button></form>
            <script>
                const form = document.getElementById('form');
                form.addEventListener('submit', event => { event.preventDefault(); document.title = 'canceled'; });
                form.requestSubmit(document.getElementById('send'));
            </script>"#;
        let mut view = View::new(&ctx, &net, "https://example.org/", html);
        view.scripts_allowed = true;
        view.toggle_script(&ctx, &net).unwrap();
        let mut title = None;
        let mut followed = None;
        for _ in 0..100 {
            if let Some(next_title) = view.poll_script() { title = Some(next_title); }
            if let Some(next) = frame_outcome(&ctx, &mut view, vec![]) { followed = Some(next); }
            if title.is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(title.as_deref(), Some("canceled"));
        assert!(followed.is_none());
        assert!(view.pending_navigation.is_empty());
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn form_submit_method_bypasses_validation_and_event() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<form id=form action=/direct-submit><input name=q value=hello required></form>
            <script>
                const form = document.getElementById('form');
                form.addEventListener('submit', () => { document.title = 'unexpected-event'; });
                form.submit();
            </script>"#;
        let mut view = View::new(&ctx, &net, "https://example.org/", html);
        view.scripts_allowed = true;
        view.toggle_script(&ctx, &net).unwrap();
        let mut followed = None;
        for _ in 0..300 {
            view.poll_script();
            if let Some(next) = frame_outcome(&ctx, &mut view, vec![]) { followed = Some(next); }
            if followed.is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == "https://example.org/direct-submit?q=hello"));
        assert_ne!(view.title(), "unexpected-event");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn click_prevent_default_blocks_link_navigation() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<style>body{margin:0}a{display:block;width:160px;height:60px}</style><a id=blocked href='/blocked'>Blocked</a><a id=allowed href='/allowed'>Allowed</a><script>document.getElementById('blocked').addEventListener('click', e => e.preventDefault());</script>";
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            if v.status.starts_with("JavaScript ativo") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        for (selector, expect_navigation) in [("#blocked", false), ("#allowed", true)] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            for pressed in [true, false] {
                let follow = frame_outcome(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
                assert!(follow.is_none(), "navigation occurred before JavaScript finished");
            }
            assert_eq!(v.pending_navigation.len(), 1);
            let mut followed = None;
            for _ in 0..250 {
                v.poll_script();
                if let Some(follow) = frame_outcome(&ctx, &mut v, vec![]) { followed = Some(follow); }
                if v.pending_navigation.is_empty() { break; }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(v.pending_navigation.is_empty(), "click response did not arrive");
            if expect_navigation {
                assert!(matches!(followed, Some(Follow::Url(ref url, false)) if url == "https://example.org/allowed"));
            } else {
                assert!(followed.is_none(), "preventDefault did not block navigation");
            }
        }
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn queued_typing_delivers_each_input_event() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<input id=field><div id=result>waiting</div><script>let n=0;document.getElementById('field').addEventListener('input', e => {document.getElementById('result').textContent = String(++n) + ':' + e.target.value;});</script>";
        let mut v = View::new(&ctx, &net, crate::net::DEMO, html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#field").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        for ch in "abcdefghijkl".chars() {
            frame(&ctx, &mut v, vec![Event::Text(ch.to_string())]);
        }
        for _ in 0..500 {
            v.poll_script();
            let id = v.doc.query_selector("#result").unwrap().unwrap();
            if v.doc.get_node(id).unwrap().text_content() == "12:abcdefghijkl" { return; }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Eventos não foram todos entregues: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn enter_commits_text_before_form_submit() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}input,button{display:block;width:160px;height:35px}</style>
            <form id=form><input id=field name=q><button id=send>Send</button></form><input id=other><div id=counter>waiting</div>
            <script>
                const field = document.getElementById('field'); let changes = 0;
                field.onchange = () => { changes++; field.value = 'committed'; };
                document.getElementById('form').onsubmit = e => {
                    e.preventDefault(); document.getElementById('counter').textContent = changes + ':' + field.value;
                };
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#field").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        frame(&ctx, &mut v, vec![Event::Text("hello".into())]);
        frame(&ctx, &mut v, vec![Event::Key {
            key: EKey::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
        }]);
        wait(&mut v, "1:committed");
        let other = v.doc.query_selector("#other").unwrap().unwrap();
        let other_rect = v.doc.get_client_bounding_rect(other).unwrap();
        let other_pos = pos2((other_rect.x + other_rect.width * 0.5) as f32, (other_rect.y + other_rect.height * 0.5) as f32);
        for point in [other_pos, pos] {
            for pressed in [true, false] {
                frame(&ctx, &mut v, vec![Event::PointerMoved(point), Event::PointerButton {
                    pos: point, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
            }
        }
        frame(&ctx, &mut v, vec![Event::Key {
            key: EKey::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
        }]);
        for _ in 0..250 {
            v.poll_script();
            if v.pending_navigation.is_empty() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        let counter = v.doc.query_selector("#counter").unwrap().unwrap();
        assert_eq!(v.doc.get_node(counter).unwrap().text_content(), "1:committed");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn text_change_fires_on_focus_loss_after_user_edit() {
        let ctx = Context::default();
        let net = Network::new();
        let html = r#"<style>body{margin:0}input{display:block;width:160px;height:35px}</style>
            <input id=first><input id=second><div id=counter>waiting</div><script>
            let changes = 0;
            document.addEventListener('change', e => {
                if (!e.bubbles || e.cancelable) throw Error('change flags');
                document.getElementById('counter').textContent = ++changes + ':' + e.target.id + ':' + e.target.value;
            });
            </script>"#;
        let mut v = View::new(&ctx, &net, "https://example.org/", html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let mut positions = vec![];
        for selector in ["#first", "#second"] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            positions.push(pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32));
        }
        let click = |v: &mut View, pos| {
            for pressed in [true, false] {
                frame(&ctx, v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
            }
        };
        click(&mut v, positions[0]);
        frame(&ctx, &mut v, vec![Event::Text("hello".into())]);
        click(&mut v, positions[1]);
        wait(&mut v, "1:first:hello");
        click(&mut v, positions[0]);
        frame(&ctx, &mut v, vec![Event::Text("!".into())]);
        click(&mut v, positions[1]);
        wait(&mut v, "2:first:hello!");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn older_script_value_does_not_overwrite_newer_typing() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<input id=field><script>document.getElementById('field').addEventListener('input', e => { e.target.value = e.target.value.toUpperCase(); });</script>";
        let mut v = View::new(&ctx, &net, crate::net::DEMO, html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            if v.script.as_ref().unwrap().poll(&mut v.doc).is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#field").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        // Consume the focus click before generating two queued input events.
        for _ in 0..250 {
            if v.script.as_ref().unwrap().poll(&mut v.doc).is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![Event::Text("a".into())]);
        frame(&ctx, &mut v, vec![Event::Text("b".into())]);
        let mut replies = 0;
        for _ in 0..250 {
            if v.script.as_ref().unwrap().poll(&mut v.doc).is_some() {
                replies += 1;
                let input = v.doc.get_node(id).unwrap().element_data().unwrap().text_input_data().unwrap();
                if replies == 1 { assert_eq!(input.editor.raw_text(), "ab"); }
                if replies == 2 { assert_eq!(input.editor.raw_text(), "AB"); return; }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Respostas de input não chegaram");
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn worker_receives_input_event_when_typing() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<input id=field><div id=result>waiting</div><script>document.getElementById('field').addEventListener('input', e => { document.getElementById('result').textContent = e.target.value; });</script>";
        let mut v = View::new(&ctx, &net, crate::net::DEMO, html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        frame(&ctx, &mut v, vec![]);
        let id = v.doc.query_selector("#field").unwrap().unwrap();
        let r = v.doc.get_client_bounding_rect(id).unwrap();
        let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        for pressed in [true, false] {
            frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
        frame(&ctx, &mut v, vec![Event::Text("hello".into())]);
        for _ in 0..250 {
            v.poll_script();
            let id = v.doc.query_selector("#result").unwrap().unwrap();
            if v.doc.get_node(id).unwrap().text_content() == "hello" { return; }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("Evento input não chegou ao script: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn worker_updates_form_value() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<input id=field value=original><script>document.getElementById('field').value = 'updated';</script>";
        let mut v = View::new(&ctx, &net, crate::net::DEMO, html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        for _ in 0..250 {
            v.poll_script();
            frame(&ctx, &mut v, vec![]);
            let id = v.doc.query_selector("#field").unwrap().unwrap();
            let node = v.doc.get_node(id).unwrap();
            let input = node.element_data().and_then(|el| el.text_input_data());
            if input.is_some_and(|data| data.editor.raw_text() == "updated") {
                assert_eq!(node.attr("value".into()), Some("original"));
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("Valor do script não chegou ao campo: {}", v.status);
    }
    #[test]
    #[ignore = "requires the compiled orbe-chrust-script in ORBE_TEST_WORKER"]
    fn worker_reads_typed_value_on_click() {
        let ctx = Context::default();
        let net = Network::new();
        let html = "<input id=field><button id=send>Send</button><div id=result>waiting</div><script>document.getElementById('send').addEventListener('click', () => { document.getElementById('result').textContent = document.getElementById('field').value; });</script>";
        let mut v = View::new(&ctx, &net, crate::net::DEMO, html);
        v.scripts_allowed = true;
        v.toggle_script(&ctx, &net).unwrap();
        // Wait for the initial script reply before sending input.
        for _ in 0..100 {
            v.poll_script();
            if v.status.contains("JavaScript") { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut v, vec![]);
        for (selector, text) in [("#field", Some("hello")), ("#send", None)] {
            let id = v.doc.query_selector(selector).unwrap().unwrap();
            let r = v.doc.get_client_bounding_rect(id).unwrap();
            let pos = pos2((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
            for pressed in [true, false] {
                frame(&ctx, &mut v, vec![Event::PointerMoved(pos), Event::PointerButton {
                    pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
                }]);
            }
            if let Some(text) = text {
                frame(&ctx, &mut v, vec![Event::Text(text.to_owned())]);
            }
        }
        for _ in 0..250 {
            v.poll_script();
            let id = v.doc.query_selector("#result").unwrap().unwrap();
            if v.doc.get_node(id).unwrap().text_content() == "hello" { return; }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("Valor digitado não chegou ao script: {}", v.status);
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
