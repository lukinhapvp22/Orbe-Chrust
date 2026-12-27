use super::*;
use egui_phosphor::regular as ic;
use Color32 as C;
const CENTER: Align2 = Align2::CENTER_CENTER;
const LEFT: Align2 = Align2::LEFT_CENTER;
const RIGHT: Align2 = Align2::RIGHT_CENTER;
use ViewportCommand as VC;

fn rgb(hex: u32) -> C {
    C::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
fn box_at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn label(p: &Painter, at: Pos2, a: Align2, s: &str, sz: f32, c: C) {
    p.text(at, a, s, FontId::proportional(sz), c);
}
fn bounded(p: &Painter, r: Rect, s: &str, sz: f32, c: C) {
    let mut job = epaint::text::LayoutJob::simple_singleline(s.into(), FontId::proportional(sz), c);
    job.wrap = epaint::text::TextWrapping {
        max_width: r.width().max(1.),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let galley = p.layout_job(job);
    p.galley(r.left_center() - vec2(0., galley.size().y / 2.), galley, c)
}
#[derive(Clone, Copy)]
struct Theme {
    bg: C,
    tab: C,
    bar: C,
    hover: C,
    text: C,
    sub: C,
    primary: C,
    chip: C,
    line: C,
}
impl Theme {
    fn new(s: &Settings) -> Self {
        let a = s.accent.min(3);
        if s.dark {
            Self {
                bg: rgb(0x202124),
                tab: rgb(0x333438),
                bar: rgb(0x1e1f22),
                hover: rgb(0x44454a),
                text: rgb(0xededf0),
                sub: rgb(0xc2c5ce),
                primary: rgb([0xabcaff, 0xa3e1cd, 0xe3b7ff, 0xffccb1][a]),
                chip: rgb(0x414754),
                line: rgb(0x4e5056),
            }
        } else {
            Self {
                bg: C::WHITE,
                tab: C::WHITE,
                bar: rgb([0xdde7f8, 0xd6f0e7, 0xefe2f9, 0xffe7d7][a]),
                hover: rgb(0xe7eaf0),
                text: rgb(0x202124),
                sub: rgb(0x515760),
                primary: rgb([0x1459ba, 0x126850, 0x7141a6, 0x993e16][a]),
                chip: rgb([0xedf2fa, 0xeaf6f2, 0xf6effb, 0xfff2ea][a]),
                line: rgb(0xd8dce2),
            }
        }
    }
}
fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
fn button(ui: &mut Ui, t: Theme, x: f32, y: f32, icon: &str, tip: &str, active: bool) -> bool {
    let r = Rect::from_center_size(pos2(x, y), Vec2::splat(32.));
    let response = hit(ui, r, (tip, x as i32, y as i32)).on_hover_text(tip);
    if response.hovered() && active {
        ui.painter().circle_filled(r.center(), 16., t.hover);
    }
    label(
        ui.painter(),
        r.center(),
        CENTER,
        icon,
        19.,
        if active {
            t.text
        } else {
            t.sub.gamma_multiply(0.42)
        },
    );
    response.clicked() && active
}
fn field(
    ui: &mut Ui,
    id: &str,
    r: Rect,
    value: &mut String,
    placeholder: &str,
    color: C,
    size: f32,
) -> Response {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(r);
    child.add(
        TextEdit::singleline(value)
            .id(Id::new(id))
            .hint_text(placeholder)
            .font(FontId::proportional(size))
            .text_color(color)
            .frame(false)
            .margin(Vec2::ZERO)
            .desired_width(r.width())
            .char_limit(16384),
    )
}
fn select_all(ctx: &Context, id: Id, n: usize) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(text::CCursorRange::two(
        text::CCursor::new(0),
        text::CCursor::new(n),
    )));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id))
}
fn maximize(ctx: &Context) {
    ctx.send_viewport_cmd(VC::Maximized(
        !ctx.input(|i| i.viewport().maximized.unwrap_or(false)),
    ))
}
fn google(p: &Painter, center: Pos2, dark: bool, scale: f32) {
    let colors =
        [0x4285f4, 0xea4335, 0xfbbc05, 0x34a853].map(|c| if dark { rgb(0xe8eaed) } else { rgb(c) });
    let pt = |x: f32, y: f32| center + vec2(x - 136., y - 46.) * scale;
    let arc = |x: f32, y: f32, r: f32, start: f32, end: f32, c: usize| {
        let points = (0..=75)
            .map(|i| {
                let a = (start + (end - start) * i as f32 / 75.).to_radians();
                pt(x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        p.add(Shape::line(points, Stroke::new(9.7 * scale, colors[c])));
    };
    let line = |x, y, a, b, c: usize| {
        p.line_segment([pt(x, y), pt(a, b)], Stroke::new(9.7 * scale, colors[c]));
    };
    arc(37., 37., 31., -44., -360., 0);
    line(37., 37., 72., 37., 0);
    for (x, c) in [(99., 1), (149., 2), (198., 0)] {
        arc(x, 49., 19.3, 0., 360., c)
    }
    line(217., 26., 217., 70., 0);
    arc(198., 69., 19., 0., 155., 0);
    line(233., 3., 233., 72., 3);
    arc(262., 49., 19., 42., 338., 1);
    line(244., 56., 281., 40., 1);
}
impl Browser {
    pub(super) fn frame(&mut self, ctx: &Context) {
        self.poll(ctx);
        let dark = self.store.data.settings.dark;
        if ctx.style().visuals.dark_mode != dark {
            ctx.set_visuals(if dark {
                Visuals::dark()
            } else {
                Visuals::light()
            })
        }
        let t = Theme::new(&self.store.data.settings);
        let keys = self.keys(ctx);
        self.command(ctx, keys);
        let mut action = Action::Idle;
        CentralPanel::default()
            .frame(Frame::NONE.fill(t.bg))
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let w = screen.width();
                let h = screen.height();
                let top = if self.full {
                    0.
                } else {
                    self.header(ui, w, t, &mut action)
                };
                let r = box_at(0., top, w, (h - top).max(1.));
                let i = self.idx;
                if self.tab().url().is_empty() {
                    self.home(ui, r, t, &mut action)
                } else if self.tab().load.is_some() {
                    ui.put(
                        Rect::from_center_size(r.center(), Vec2::splat(30.)),
                        Spinner::new().color(t.primary),
                    );
                    ctx.request_repaint_after(Duration::from_millis(80));
                } else if self.tabs[i].view.is_some() {
                    let zoom = self.tabs[i].zoom as f32 / 100.;
                    let enabled = self.panel == Panel::None
                        && !self.changed
                        && matches!(action, Action::Idle);
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.tabs[i]
                            .view
                            .as_mut()
                            .unwrap()
                            .show(ui, r, zoom, dark, enabled)
                    }));
                    match result {
                        Ok(Some(Follow::Url(url, blank))) => {
                            if let Some(s) = web(&url) {
                                action = if blank {
                                    Action::Open(s)
                                } else {
                                    Action::Go(s)
                                }
                            } else {
                                self.tell("Esse tipo de link não é suportado.")
                            }
                        }
                        Ok(Some(Follow::Blocked)) => {
                            self.tell("O envio de formulários por POST ainda não é suportado.")
                        }
                        Err(_) => {
                            self.tabs[i].view = None;
                            let tab = &mut self.tabs[i];
                            if let Some(html) = tab.retry_html.take() {
                                let policy = crate::assets::Policy {
                                    blocked: true,
                                    ..Default::default()
                                };
                                if let Ok(mut v) =
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        View::from_page(ctx, &self.net, tab.url(), &html, policy)
                                    }))
                                {
                                    v.status =
                                        "Modo de leitura • recursos externos e scripts desativados"
                                            .into();
                                    tab.view = Some(Box::new(v));
                                    self.tell("Layout simplificado após falha de renderização.");
                                    ctx.request_repaint();
                                }
                            }
                            if self.tabs[i].view.is_none() {
                                self.tabs[i].error =
                                    "O mecanismo de layout encontrou um erro.".into()
                            }
                        }
                        _ => (),
                    }
                } else {
                    let p = ui.painter().clone();
                    let anchor = r.center() - vec2(235., 92.);
                    label(&p, anchor, LEFT, ic::GLOBE_X, 46., t.sub);
                    label(
                        &p,
                        anchor + vec2(0., 62.),
                        LEFT,
                        "Não foi possível abrir esta página",
                        26.,
                        t.text,
                    );
                    bounded(
                        &p,
                        Rect::from_min_size(anchor + vec2(0., 84.), vec2(520., 32.)),
                        &self.tab().error,
                        15.,
                        t.sub,
                    );
                    let retry = Rect::from_min_size(anchor + vec2(0., 145.), vec2(132., 40.));
                    p.rect_filled(retry, 20, t.primary);
                    label(&p, retry.center(), CENTER, "Tentar de novo", 14., t.bg);
                    if hit(ui, retry, "retry").clicked() {
                        action = Action::Refresh
                    }
                }
                if self.panel != Panel::None {
                    self.overlay(ctx, w, h, t, &mut action)
                }
                if self.changed && !self.full && self.panel == Panel::None {
                    self.suggest(ctx, w, t, &mut action)
                }
                if let Some((msg, when)) = &self.notice {
                    if when.elapsed() < Duration::from_secs(4) {
                        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("notice")));
                        let g = p.layout_no_wrap(msg.clone(), FontId::proportional(14.), C::WHITE);
                        let r = Rect::from_center_size(
                            pos2(w / 2., h - 52.),
                            g.size() + vec2(40., 24.),
                        );
                        p.rect_filled(r, 12, rgb(0x303237));
                        p.galley(r.min + vec2(20., 12.), g, C::WHITE);
                        ctx.request_repaint_after(Duration::from_secs(1));
                    } else {
                        self.notice = None
                    }
                }
                if !self.full && !ctx.input(|i| i.viewport().maximized.unwrap_or_default()) {
                    resize(ui, screen)
                }
            });
        self.command(ctx, action);
    }
    fn header(&mut self, ui: &mut Ui, w: f32, t: Theme, a: &mut Action) -> f32 {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let i = self.idx;
        let bar = self.store.data.settings.bar;
        let show_home = self.store.data.settings.show_home;
        let height = if bar { 122. } else { 90. };
        p.rect_filled(box_at(0., 0., w, height), 0, t.tab);
        p.rect_filled(box_at(0., 0., w, 42.), 0, t.bar);
        p.rect_filled(box_at(6., 6., 30., 30.), 10, t.chip);
        if button(ui, t, 21., 21., ic::CARET_DOWN, "Pesquisar guias", true) {
            *a = Action::Panel(Panel::All)
        }
        let space = w - 258.;
        let count = self.tabs.len().min((space / 107.) as usize).max(1);
        let width = (space / count as f32).min(249.);
        self.first = self
            .first
            .min(i)
            .max((i + 1).saturating_sub(count))
            .min(self.tabs.len() - count);
        let mut x = 43.;
        for j in self.first..self.first + count {
            let tab = &self.tabs[j];
            let active = j == i;
            let rect = box_at(x, 6., width - 2., 36.);
            let response = ui.interact(
                rect.shrink2(vec2(0., 1.)),
                Id::new(("tab", j)),
                Sense::click_and_drag(),
            );
            if active || response.hovered() {
                p.rect_filled(
                    rect,
                    CornerRadius {
                        nw: 12,
                        ne: 12,
                        sw: 0,
                        se: 0,
                    },
                    if active { t.tab } else { t.chip },
                );
            } else if j + 1 != i {
                p.vline(
                    rect.right(),
                    14.0..=31.,
                    Stroke::new(1.0_f32, t.sub.gamma_multiply(0.28)),
                );
            }
            if tab.load.is_some() {
                ui.put(
                    box_at(x + 10., 15., 16., 16.),
                    Spinner::new().color(t.primary),
                );
            } else {
                label(
                    &p,
                    pos2(x + 19., 24.),
                    CENTER,
                    if tab.url().is_empty() {
                        if self.store.private {
                            ic::DETECTIVE
                        } else {
                            ic::GOOGLE_LOGO
                        }
                    } else {
                        ic::GLOBE
                    },
                    17.,
                    t.primary,
                )
            }
            bounded(
                &p,
                box_at(x + 35., 8., width - 70., 31.),
                &tab.title,
                13.,
                t.text,
            );
            let close = box_at(x + width - 32., 13., 21., 21.);
            let cr = hit(ui, close, ("close", j));
            if cr.hovered() {
                p.circle_filled(close.center(), 10., t.hover);
            }
            label(&p, close.center(), CENTER, ic::X, 13., t.text);
            if cr.clicked() || response.middle_clicked() {
                *a = Action::Close(j)
            } else if response.clicked() {
                *a = Action::Select(j)
            }
            if response.drag_stopped() {
                if let Some(pos) = ctx.pointer_latest_pos() {
                    let target =
                        self.first + (((pos.x - 43.) / width).max(0.) as usize).min(count - 1);
                    *a = Action::Move(j, target)
                }
            }
            response.on_hover_text(&tab.title);
            x += width;
        }
        if button(ui, t, x + 19., 22., ic::PLUS, "Nova guia (Ctrl+T)", true) {
            *a = Action::New
        }
        if w - x > 320. {
            let mark = pos2(w - 250., 21.);
            p.circle_filled(mark, 9., t.primary);
            p.circle_stroke(mark, 5., Stroke::new(1.8_f32, t.bg));
            label(&p, mark + vec2(16., 0.), LEFT, "Orbe Chrust", 14., t.text);
        }
        let drag = ui.interact(
            box_at(x + 40., 4., (w - x - 180.).max(1.), 37.),
            Id::new("move"),
            Sense::click_and_drag(),
        );
        if drag.drag_started() {
            ctx.send_viewport_cmd(VC::StartDrag)
        }
        if drag.double_clicked() {
            maximize(&ctx)
        }
        for (j, k) in [ic::MINUS, ic::SQUARE, ic::X].into_iter().enumerate() {
            let r = box_at(w - 138. + 46. * j as f32, 0., 46., 38.);
            let resp = hit(ui, r, ("window", j));
            if resp.hovered() {
                p.rect_filled(r, 0, if j == 2 { rgb(0xc42b1c) } else { t.hover });
            }
            label(
                &p,
                r.center(),
                CENTER,
                k,
                if j == 1 { 13. } else { 16. },
                if resp.hovered() && j == 2 {
                    C::WHITE
                } else {
                    t.text
                },
            );
            if resp.clicked() {
                match j {
                    0 => ctx.send_viewport_cmd(VC::Minimized(true)),
                    1 => maximize(&ctx),
                    _ => *a = Action::Exit,
                }
            }
        }
        if button(
            ui,
            t,
            22.,
            66.,
            ic::ARROW_LEFT,
            "Voltar (Alt+←)",
            self.tab().at > 0,
        ) {
            *a = Action::Back
        }
        if button(
            ui,
            t,
            59.,
            66.,
            ic::ARROW_RIGHT,
            "Avançar (Alt+→)",
            self.tab().at + 1 < self.tab().stack.len(),
        ) {
            *a = Action::Next
        }
        let busy = self.tab().load.is_some();
        if button(
            ui,
            t,
            96.,
            66.,
            if busy { ic::X } else { ic::ARROW_CLOCKWISE },
            if busy { "Parar" } else { "Recarregar (F5)" },
            true,
        ) {
            *a = if busy { Action::Stop } else { Action::Refresh }
        }
        if show_home && button(ui, t, 132., 66., ic::HOUSE, "Início", true) {
            *a = Action::New
        }
        let start = if show_home { 155. } else { 119. };
        let field_r = box_at(start, 48., w - start - 126., 36.);
        let id = Id::new("address");
        let focus = ctx.memory(|m| m.has_focus(id)) || self.focus;
        p.rect_filled(field_r, 18, t.chip);
        if focus {
            p.rect_stroke(
                field_r,
                18,
                Stroke::new(1.7_f32, t.primary),
                StrokeKind::Inside,
            );
        }
        p.circle_filled(pos2(start + 19., 66.), 12., t.tab);
        if button(
            ui,
            t,
            start + 19.,
            66.,
            if self.tab().url().is_empty() {
                ic::MAGNIFYING_GLASS
            } else {
                ic::SLIDERS_HORIZONTAL
            },
            "Sobre esta página",
            true,
        ) {
            *a = Action::Panel(Panel::Info)
        }
        let mut addr_box = field_r.shrink2(vec2(41., 3.));
        if let Some((hint, url)) =
            alternate_search(self.tab().url()).filter(|_| !focus && !self.changed)
        {
            addr_box.max.x -= 38.;
            if button(
                ui,
                t,
                field_r.right() - 57.,
                66.,
                ic::MAGNIFYING_GLASS,
                hint,
                true,
            ) {
                *a = Action::Go(url)
            }
        }
        let resp = field(
            ui,
            "address",
            addr_box,
            &mut self.addr,
            "Pesquisar ou digitar um endereço",
            t.text,
            15.,
        );
        if self.focus || resp.gained_focus() && !resp.changed() {
            select_all(&ctx, id, self.addr.chars().count());
            self.focus = false
        }
        if resp.changed() {
            self.changed = true;
            self.panel = Panel::None
        }
        if resp.lost_focus() {
            if ctx.input(|i| i.key_pressed(Key::Enter)) {
                *a = Action::Go(self.addr.clone())
            } else if !ctx.input(|i| i.pointer.any_down()) {
                self.changed = false;
                self.addr = self.tab().url().into()
            }
        }
        if self.changed
            && !resp.has_focus()
            && !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released())
        {
            self.changed = false;
            self.addr = self.tab().url().into()
        }
        let mut st = t;
        if self.starred() {
            st.text = t.primary;
        }
        if button(
            ui,
            st,
            field_r.right() - 20.,
            66.,
            if self.starred() { "★" } else { ic::STAR },
            "Favoritar (Ctrl+D)",
            true,
        ) {
            *a = Action::Star
        }
        if button(ui, t, w - 101., 66., ic::BOOKMARKS, "Favoritos", true) {
            *a = Action::Panel(Panel::Bookmarks)
        }
        p.circle_filled(pos2(w - 62., 66.), 13., t.primary);
        let profile =
            hit(ui, box_at(w - 77., 51., 30., 30.), "profile").on_hover_text("Perfil local");
        label(
            &p,
            pos2(w - 62., 66.),
            CENTER,
            if self.store.private {
                ic::DETECTIVE
            } else {
                "O"
            },
            16.,
            t.bg,
        );
        if profile.clicked() {
            *a = Action::Panel(Panel::Settings)
        }
        if button(
            ui,
            t,
            w - 23.,
            66.,
            ic::DOTS_THREE_VERTICAL,
            "Menu do Orbe Chrust",
            true,
        ) {
            *a = Action::Panel(Panel::Menu)
        }
        if bar {
            let mut x = 10.;
            for (j, l) in self.store.data.bookmarks.iter().enumerate() {
                if x > w - 220. {
                    break;
                }
                let size = (l.title.chars().count() as f32 * 7. + 40.).min(175.);
                let r = box_at(x, 91., size, 27.);
                let res = hit(ui, r, ("bookmark", j));
                if res.hovered() {
                    p.rect_filled(r, 12, t.hover);
                }
                label(
                    &p,
                    r.left_center() + vec2(14., 0.),
                    CENTER,
                    ic::GLOBE,
                    16.,
                    t.primary,
                );
                bounded(
                    &p,
                    r.shrink2(vec2(15., 0.)).translate(vec2(13., 0.)),
                    &l.title,
                    13.,
                    t.text,
                );
                if res.clicked() {
                    *a = Action::Go(l.url.clone())
                }
                x += size + 3.;
            }
            let r = box_at(w - 145., 91., 137., 27.);
            label(&p, r.center(), CENTER, "Todos os favoritos", 13., t.sub);
            if hit(ui, r, "allmarks").clicked() {
                *a = Action::Panel(Panel::Bookmarks)
            }
        }
        p.hline(0.0..=w, height - 0.5, Stroke::new(1.0_f32, t.line));
        height
    }
    fn home(&mut self, ui: &mut Ui, r: Rect, t: Theme, a: &mut Action) {
        let w = r.width();
        let p = ui.painter().clone();
        let x = w / 2.;
        let y = r.top() + (r.height() * 0.30).clamp(83., 225.);
        let engine = self.store.data.settings.engine;
        if self.store.private {
            label(&p, pos2(x, y - 15.), CENTER, ic::DETECTIVE, 55., t.text);
            label(
                &p,
                pos2(x, y + 35.),
                CENTER,
                "O histórico desta janela não será salvo",
                16.,
                t.sub,
            );
        } else if engine == 0 {
            google(&p, pos2(x - 5., y), self.store.data.settings.dark, 0.98)
        } else {
            label(&p, pos2(x, y), CENTER, ENGINES[engine], 58., t.primary)
        }
        let q = Rect::from_center_size(pos2(x, y + 105.), vec2((w - 130.).min(680.), 52.));
        for j in (1..=7).rev() {
            p.rect_filled(
                q.expand(j as f32).translate(vec2(0., 1.5)),
                27 + j,
                C::from_black_alpha(4),
            );
        }
        p.rect_filled(q, 26, t.tab);
        p.rect_stroke(q, 26, Stroke::new(1.0_f32, t.line), StrokeKind::Inside);
        label(
            &p,
            q.left_center() + vec2(27., 0.),
            CENTER,
            ic::MAGNIFYING_GLASS,
            21.,
            t.sub,
        );
        let ix = self.idx;
        let res = field(
            ui,
            "search",
            q.shrink2(vec2(52., 4.)),
            &mut self.tabs[ix].query,
            &format!("Pesquise no {} ou digite uma URL", ENGINES[engine]),
            t.text,
            16.,
        );
        if (res.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            || button(
                ui,
                t,
                q.right() - 27.,
                q.center().y,
                ic::ARROW_RIGHT,
                "Pesquisar",
                true,
            )
        {
            *a = Action::Go(self.tab().query.clone())
        }
        if !self.store.data.settings.hide_shortcuts {
            let mut tiles = self.store.data.tiles();
            let size = 100_f32.min((w - 32.) / (tiles.len() + 1) as f32);
            let mut remove = None;
            for j in 0..=tiles.len() {
                let b = Rect::from_center_size(
                    pos2(x + (j as f32 - tiles.len() as f32 / 2.) * size, y + 205.),
                    vec2(size - 2., 101.),
                );
                let rr = hit(ui, b, ("tile", j));
                let more = tiles.get(j).is_none();
                if rr.hovered() {
                    p.rect_filled(b, 12, t.chip);
                }
                let c = b.center() - vec2(0., 12.);
                let (ico, color) = match tiles.get(j).map(|l| l.url.as_str()) {
                    None => (ic::PLUS, t.primary),
                    Some(DEMO) => (ic::BOOK_OPEN, t.primary),
                    Some(u) if u.contains("wikipedia") => ("W", t.text),
                    Some(u) if u.contains("rust-lang") => (ic::GEAR, rgb(0xe36a2f)),
                    Some(u) if u.contains("ycombinator") => (ic::NEWSPAPER, rgb(0xf46522)),
                    Some(u) if u.contains("duckduckgo") => (ic::MAGNIFYING_GLASS, rgb(0xd66335)),
                    _ => (ic::GLOBE, t.primary),
                };
                p.circle_filled(c, 24., if more { t.bar } else { t.chip });
                label(&p, c, CENTER, ico, 25., color);
                let name = tiles.get(j).map_or("Adicionar", |l| l.title.as_str());
                let caption = if name.chars().count() as f32 * 6.5 > size - 6. {
                    format!(
                        "{}…",
                        name.chars()
                            .take(((size - 12.) / 7.) as usize)
                            .collect::<String>()
                    )
                } else {
                    name.into()
                };
                label(
                    &p,
                    b.center() + vec2(0., 32.),
                    CENTER,
                    &caption,
                    13.,
                    t.text,
                );
                if rr.clicked() {
                    *a = if more {
                        Action::Panel(Panel::Add)
                    } else {
                        Action::Go(tiles[j].url.clone())
                    }
                }
                if !more && rr.secondary_clicked() {
                    remove = Some(j)
                }
                if !more {
                    rr.on_hover_text(format!("{}\nBotão direito para remover", tiles[j].url));
                }
            }
            if let Some(j) = remove {
                tiles.remove(j);
                self.edit(|d| d.shortcuts = Some(tiles))
            }
        }
        let b = box_at(w - 160., r.bottom() - 53., 139., 35.);
        let res = hit(ui, b, "customize");
        p.rect_filled(b, 18, if res.hovered() { t.hover } else { t.bar });
        label(
            &p,
            b.center(),
            CENTER,
            &format!("{}  Personalizar", ic::PENCIL_SIMPLE),
            14.,
            t.primary,
        );
        if res.clicked() {
            *a = Action::Panel(Panel::Settings)
        }
        let rr = box_at(16., r.bottom() - 53., 212., 35.);
        label(
            &p,
            rr.left_center() + vec2(7., 0.),
            LEFT,
            "Orbe Chrust  •  Experimental",
            13.,
            t.sub,
        );
        if hit(ui, rr, "about").clicked() {
            *a = Action::Go(DEMO.into())
        }
    }
    fn suggest(&self, ctx: &Context, w: f32, t: Theme, a: &mut Action) {
        let list = self.store.data.suggestions(&self.addr);
        if list.is_empty() {
            return;
        }
        let start = if self.store.data.settings.show_home {
            155.
        } else {
            119.
        };
        Area::new(Id::new("suggestions"))
            .order(Order::Foreground)
            .fixed_pos(pos2(start, 85.))
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(t.tab)
                    .corner_radius(15)
                    .stroke(Stroke::new(1.0_f32, t.line))
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_width(w - start - 140.);
                        for entry in list {
                            if row(
                                ui,
                                t,
                                ic::CLOCK_COUNTER_CLOCKWISE,
                                &format!("{}    {}", entry.title, entry.url),
                                "",
                            ) {
                                *a = Action::Go(entry.url)
                            }
                        }
                    });
            });
    }
    fn overlay(&mut self, ctx: &Context, w: f32, h: f32, t: Theme, a: &mut Action) {
        let panel = self.panel;
        let menu = panel == Panel::Menu;
        let width = if menu { 322. } else { 425. };
        let top = if self.full {
            8.
        } else if panel == Panel::All {
            42.
        } else {
            84.
        };
        let left = if panel == Panel::All {
            8.
        } else {
            w - width - 10.
        };
        let response=Area::new(Id::new(("panel",panel as u8))).order(Order::Foreground).fixed_pos(pos2(left,top)).movable(false).show(ctx,|ui|{
 Frame::NONE.fill(t.tab).corner_radius(16).shadow(epaint::Shadow{offset:[0,5],blur:19,spread:1,color:C::from_black_alpha(42)}).stroke(Stroke::new(1.0_f32,t.line)).inner_margin(13).show(ui,|ui|{
 ui.set_width(width-28.);
 ui.spacing_mut().item_spacing.y=3.;
 if !menu{
   let title=match panel{Panel::Find=>"Localizar na página",Panel::History=>"Histórico",Panel::Bookmarks=>"Favoritos",Panel::Settings=>"Configurações",Panel::Add=>"Adicionar atalho",Panel::All=>"Pesquisar guias",_=>"Sobre esta página"};
   let (r,_)=ui.allocate_exact_size(vec2(ui.available_width(),40.),Sense::hover());
   label(ui.painter(),r.left_center()+vec2(9.,0.),LEFT,title,19.,t.text);
   if button(ui,t,r.right()-17.,r.center().y,ic::X,"Fechar",true){*a=Action::Panel(Panel::None)}
 }
 ScrollArea::vertical().max_height(h-top-if menu{42.}else{88.}).auto_shrink([false,true]).show(ui,|ui|{
 match panel{
 Panel::Menu=>{
    for (symbol,name,key,act) in [
     (ic::PLUS,"Nova guia","Ctrl+T",Action::New),
     (ic::BROWSER,"Nova janela","Ctrl+N",Action::Window(false)),
     (ic::DETECTIVE,"Janela privada","Ctrl+Shift+N",Action::Window(true)),
     (ic::ARROW_COUNTER_CLOCKWISE,"Reabrir guia","Ctrl+Shift+T",Action::Reopen),
     (ic::MAGNIFYING_GLASS,"Localizar","Ctrl+F",Action::Panel(Panel::Find)),
     (ic::CLOCK_COUNTER_CLOCKWISE,"Histórico","Ctrl+H",Action::Panel(Panel::History)),
     (ic::BOOKMARKS,"Favoritos","Ctrl+Shift+O",Action::Panel(Panel::Bookmarks)),
     (ic::STAR,if self.starred(){"Remover dos favoritos"}else{"Favoritar página"},"Ctrl+D",Action::Star)
    ]{if row(ui,t,symbol,name,key){*a=act}}
    ui.separator();
    let (b,_)=ui.allocate_exact_size(vec2(ui.available_width(),34.),Sense::hover());let y=b.center().y;
    label(ui.painter(),b.left_center()+vec2(14.,0.),LEFT,"Zoom",14.,t.text);
    if button(ui,t,b.right()-157.,y,ic::MINUS,"Diminuir",true){*a=Action::Zoom(-10)}
    let z=Rect::from_center_size(pos2(b.right()-106.,y),vec2(58.,31.));
    label(ui.painter(),z.center(),CENTER,&format!("{}%",self.tab().zoom),14.,t.text);
    if hit(ui,z,"reset").clicked(){*a=Action::Zoom(0)}
    if button(ui,t,b.right()-55.,y,ic::PLUS,"Aumentar",true){*a=Action::Zoom(10)}
    if button(ui,t,b.right()-16.,y,ic::ARROWS_OUT,"Tela cheia (F11)",true){*a=Action::Full}
    ui.separator();
    if self.tab().view.is_some() && row(ui,t,ic::CODE,"JavaScript e página",""){*a=Action::Panel(Panel::Info)}
    if row(ui,t,ic::GEAR,"Configurações",""){*a=Action::Panel(Panel::Settings)}
    if row(ui,t,ic::BOOK_OPEN,"Primeiros passos",""){*a=Action::Go(DEMO.into())}
    if row(ui,t,ic::X,"Sair",""){*a=Action::Exit}
 }
 Panel::Find=>{
   if let Some(view)=self.tabs[self.idx].view.as_mut(){
    ui.horizontal(|ui|{
      let res=ui.add(TextEdit::singleline(&mut view.find.query).hint_text("Buscar texto").char_limit(512).desired_width(208.).margin(vec2(9.,9.)));
      res.request_focus();
      let enter=ui.input(|i|i.key_pressed(Key::Enter));
      let prev=ui.button(format!("{} Anterior",ic::CARET_UP)).clicked()||(enter&&ui.input(|i|i.modifiers.shift));
      let next=ui.button(format!("{} Próximo",ic::CARET_DOWN)).clicked()||enter;
      if res.changed(){view.search(ctx,0)}else if prev{view.search(ctx,-1)}else if next{view.search(ctx,1)}
    });
    let n=view.find.count;ui.add_space(7.);
    ui.label(if view.find.query.is_empty(){"Enter avança • Shift + Enter volta".into()}else if n==0{"Nenhuma ocorrência".into()}else{format!("{} de {n}",view.find.current+1)});
   }else{ui.label("Abra uma página para pesquisar o texto.");}
 }
 Panel::Settings=>{
    let mut s=self.store.data.settings.clone();
    ui.add_space(6.);ui.label(if self.store.private{"Janela privada • mudanças temporárias"}else{"Perfil local • Orbe Chrust 0.8"});ui.add_space(9.);
    ui.label(RichText::new("Mecanismo de pesquisa").strong());
    ui.horizontal(|ui|{for (index,name) in ENGINES.iter().enumerate(){ui.radio_value(&mut s.engine,index,*name);}});
    ui.label(RichText::new("Para busca sem JavaScript, use o DuckDuckGo em HTML.").size(12.).color(t.sub));
    ui.add_space(10.);ui.separator();
    ui.label(RichText::new("Aparência").strong());
    ui.horizontal(|ui|{for (index,color) in [0x74a9ff,0x64be98,0xc698f0,0xffa16a].into_iter().enumerate(){
       let (r,res)=ui.allocate_exact_size(Vec2::splat(38.),Sense::click());ui.painter().circle_filled(r.center(),15.,rgb(color));
       if index==s.accent{label(ui.painter(),r.center(),CENTER,ic::CHECK,19.,C::BLACK)}
       if res.clicked(){s.accent=index}
    }});
    ui.spacing_mut().item_spacing.y=9.;
    ui.checkbox(&mut s.dark,"Tema escuro");
    ui.checkbox(&mut s.bar,"Mostrar barra de favoritos");
    ui.checkbox(&mut s.show_home,"Mostrar botão de início");
    ui.checkbox(&mut s.hide_shortcuts,"Ocultar atalhos na nova guia");
    if !self.store.private{ui.checkbox(&mut s.restore,"Restaurar páginas ao iniciar (até 20)");}
    if s!=self.store.data.settings{self.edit(|d|{if !s.restore{d.session.clear()} d.settings=s})}
    ui.separator();
    if row(ui,t,ic::ARROW_COUNTER_CLOCKWISE,"Restaurar atalhos originais",""){self.edit(|d|d.shortcuts=None)}
    if row(ui,t,ic::BOOK_OPEN,"Conheça o Orbe Chrust",""){*a=Action::Go(DEMO.into())}
    ui.label(RichText::new("JavaScript e WebAssembly experimentais. Ative por página em Sobre esta página. Sem isolamento completo. Evite dados sensíveis.").size(13.).color(t.sub));
 }
 Panel::History|Panel::Bookmarks|Panel::All=>{
    let tabs=panel==Panel::All;let history=panel==Panel::History;
    let items:Vec<Link>=if tabs{self.tabs.iter().map(|tab|Link::new(&tab.title,tab.url())).collect()}else if history{self.store.data.history.clone()}else{self.store.data.bookmarks.clone()};
    ui.add(TextEdit::singleline(&mut self.filter).hint_text("Pesquisar").desired_width(f32::INFINITY).margin(vec2(12.,8.)));
    if history&&!items.is_empty()&&row(ui,t,ic::TRASH,if self.confirm{"Confirmar exclusão do histórico"}else{"Limpar histórico"},""){
       if self.confirm{self.closed.clear();self.edit(|d|{d.history.clear();d.session.clear()});self.confirm=false}else{self.confirm=true}
    }
    let q=self.filter.to_lowercase();let mut n=0;
    for (j,l) in items.iter().enumerate().filter(|(_,l)|l.title.to_lowercase().contains(&q)||l.url.to_lowercase().contains(&q)){
     n+=1;let (r,res)=ui.allocate_exact_size(vec2(ui.available_width(),50.),Sense::click());
     if !ui.is_rect_visible(r){continue}
     if res.hovered(){ui.painter().rect_filled(r,9,t.chip);}
     bounded(ui.painter(),box_at(r.left()+8.,r.top()+4.,r.width()-53.,21.),&l.title,14.,t.text);
     bounded(ui.painter(),box_at(r.left()+8.,r.top()+25.,r.width()-53.,20.),&l.url,12.,t.sub);
     if button(ui,t,r.right()-18.,r.center().y,ic::X,if tabs{"Fechar guia"}else{"Remover"},true){
        if tabs{*a=Action::Close(j)}else{self.edit(|d|{let list=if history{&mut d.history}else{&mut d.bookmarks};list.retain(|a|a.url!=l.url)});break}
     }else if res.clicked(){*a=if tabs{Action::Select(j)}else{Action::Go(l.url.clone())}}
    }
    if n==0{ui.add_space(16.);ui.label(if history&&self.store.private{"Esta janela não registra histórico."}else{"Nenhum item encontrado."});ui.add_space(15.)}
 }
 Panel::Add=>{
    ui.label("Nome");ui.add(TextEdit::singleline(&mut self.tile_title).char_limit(30).desired_width(f32::INFINITY));
    ui.label("Endereço");ui.add(TextEdit::singleline(&mut self.tile_url).hint_text("https://exemplo.com").desired_width(f32::INFINITY));
    ui.add_space(10.);
    if ui.button("Salvar atalho").clicked()||ui.input(|i|i.key_pressed(Key::Enter)){
     let mut list=self.store.data.tiles();
     let s=self.tile_url.trim();
     if list.len()>=8{self.tell("Remova um atalho com o botão direito antes de adicionar outro.")}
     else if let Some(url)=web(s).or_else(||web(&format!("https://{s}"))){
        list.push(Link::new(&self.tile_title,&url));self.edit(|d|d.shortcuts=Some(list));*a=Action::Panel(Panel::None)
     }else{self.tell("Digite um endereço válido.")}
    }
 }
 Panel::Info=>{
   let url=self.tab().url();ui.label(if url.starts_with("https://"){"Endereço HTTPS"}else if url.starts_with("http://"){"HTTP sem criptografia"}else{"Página local do Orbe Chrust"});
   ui.add_space(6.);ui.label(url);ui.add_space(6.);
   if !url.is_empty()&&row(ui,t,ic::COPY,"Copiar endereço",""){ctx.copy_text(url.into());*a=Action::Panel(Panel::None)}
   if let Some(view)=&self.tab().view{
    ui.separator();ui.label(RichText::new(&view.status).strong());
    ui.label("Modo experimental para páginas confiáveis. Executa apenas alguns scripts. A permissão termina ao navegar ou recarregar.");
    if view.scripts_allowed&&row(ui,t,ic::CODE,if view.scripting(){"Encerrar JavaScript"}else{"Executar JavaScript nesta página"},""){*a=Action::Script}
    ui.separator();
   }
   ui.label("Motor experimental em Rust. Imagens, fontes e estilos externos podem ser carregados por HTTPS. Este navegador não tem o isolamento de processos do Chrome.");
 }
 _=>()
 }
 });
 });});
        if response.response.clicked_elsewhere() && matches!(a, Action::Idle) {
            *a = Action::Panel(Panel::None)
        }
    }
}
fn row(ui: &mut Ui, t: Theme, icon: &str, name: &str, key: &str) -> bool {
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let p = ui.painter();
    if res.hovered() {
        p.rect_filled(r, 8, t.chip);
    }
    label(p, r.left_center() + vec2(19., 0.), CENTER, icon, 18., t.sub);
    bounded(
        p,
        box_at(
            r.left() + 39.,
            r.top(),
            r.width() - 48. - key.len() as f32 * 6.6,
            32.,
        ),
        name,
        14.,
        t.text,
    );
    label(p, r.right_center() - vec2(9., 0.), RIGHT, key, 12., t.sub);
    res.clicked()
}
fn resize(ui: &mut Ui, r: Rect) {
    use ResizeDirection::*;
    let Some(p) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let d = match (
        p.x < 5.,
        p.x > r.width() - 5.,
        p.y < 4.,
        p.y > r.height() - 5.,
    ) {
        (true, _, true, _) => (NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ui.ctx().set_cursor_icon(d.1);
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(VC::BeginResize(d.0))
    }
}
