// Offscreen reproduction of the egui/Glow frame. Linux test binary only.
// Each site runs in its own process with a fresh profile.
use super::*;
use eframe::{egui_glow::Painter as GlPainter, glow};
use std::{
    env,
    ffi::{c_char, c_void, CString},
    ptr::{null, null_mut},
    sync::Arc,
    thread,
};
type Handle = *mut c_void;
const SIZE: [u32; 2] = [1440, 900];
#[link(name = "libEGL.so.1", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn eglGetPlatformDisplay(platform: u32, native: Handle, attributes: *const isize) -> Handle;
    fn eglInitialize(d: Handle, major: *mut i32, minor: *mut i32) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglChooseConfig(
        d: Handle,
        attrs: *const i32,
        c: *mut Handle,
        n: i32,
        found: *mut i32,
    ) -> u32;
    fn eglCreatePbufferSurface(d: Handle, c: Handle, attrs: *const i32) -> Handle;
    fn eglCreateContext(d: Handle, c: Handle, share: Handle, attrs: *const i32) -> Handle;
    fn eglMakeCurrent(d: Handle, draw: Handle, read: Handle, context: Handle) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglDestroyContext(d: Handle, c: Handle) -> u32;
    fn eglDestroySurface(d: Handle, s: Handle) -> u32;
    fn eglTerminate(d: Handle) -> u32;
}
struct Screen {
    display: Handle,
    surface: Handle,
    context: Handle,
    painter: GlPainter,
}
impl Screen {
    fn new() -> Self {
        // EGL_PLATFORM_SURFACELESS_MESA, EGL_OPENGL_API, 8 bits per component.
        unsafe {
            let display = eglGetPlatformDisplay(0x31DD, null_mut(), null());
            assert!(!display.is_null());
            assert_ne!(eglInitialize(display, null_mut(), null_mut()), 0);
            assert_ne!(eglBindAPI(0x30A2), 0);
            let (mut config, mut n) = (null_mut(), 0);
            let attrs = [
                0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3038,
            ];
            assert_ne!(
                eglChooseConfig(display, attrs.as_ptr(), &mut config, 1, &mut n),
                0
            );
            assert_eq!(n, 1);
            let surface = eglCreatePbufferSurface(
                display,
                config,
                [0x3057, SIZE[0] as i32, 0x3056, SIZE[1] as i32, 0x3038].as_ptr(),
            );
            let context = eglCreateContext(display, config, null_mut(), [0x3038].as_ptr());
            assert!(!surface.is_null() && !context.is_null());
            assert_ne!(eglMakeCurrent(display, surface, surface, context), 0);
            let gl = glow::Context::from_loader_function(|name| {
                eglGetProcAddress(CString::new(name).unwrap().as_ptr())
            });
            let painter = GlPainter::new(Arc::new(gl), "", None, false).unwrap();
            Self {
                display,
                surface,
                context,
                painter,
            }
        }
    }
    fn draw(&mut self, ctx: &Context, b: &mut Browser, events: Vec<Event>) {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32));
        let o = ctx.run(
            RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ctx| b.frame(ctx),
        );
        let shapes = ctx.tessellate(o.shapes, o.pixels_per_point);
        self.painter.clear(SIZE, [1.; 4]);
        self.painter.paint_and_update_textures(
            SIZE,
            o.pixels_per_point,
            &shapes,
            &o.textures_delta,
        );
    }
    fn save(&self, suffix: &str) {
        let path = format!("{}{}.png", env::var("CHRUST_OUT").unwrap(), suffix);
        let pixels = self.painter.read_screen_rgba(SIZE);
        let data = pixels
            .pixels
            .iter()
            .flat_map(|c| c.to_array())
            .collect::<Vec<_>>();
        image::save_buffer(path, &data, SIZE[0], SIZE[1], image::ColorType::Rgba8).unwrap();
    }
    fn click(&mut self, ctx: &Context, b: &mut Browser, p: Pos2) {
        let pos = p + vec2(0., if b.store.data.settings.bar { 122. } else { 90. });
        self.draw(ctx, b, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.draw(
                ctx,
                b,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.painter.destroy();
        unsafe {
            eglMakeCurrent(self.display, null_mut(), null_mut(), null_mut());
            eglDestroyContext(self.display, self.context);
            eglDestroySurface(self.display, self.surface);
            eglTerminate(self.display);
        }
    }
}
fn wait(ctx: &Context, b: &mut Browser) {
    let start = Instant::now();
    while b.tab().load.is_some() {
        assert!(start.elapsed() < Duration::from_secs(36), "timeout");
        thread::sleep(Duration::from_millis(25));
        b.poll(ctx)
    }
    println!(
        "PAGE {:?} {:?} {:?}",
        b.tab().url(),
        b.tab().title,
        b.tab().error
    );
}
#[test]
#[ignore = "uses public network, Mesa EGL and CHRUST_OUT"]
fn run() {
    let ctx = Context::default();
    settings(&ctx);
    let dir = env::temp_dir().join(format!(
        "chrust-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut b = Browser::new(&ctx, dir.join("profile"), false, true, None);
    let mut s = Screen::new();
    let url = env::var("CHRUST_URL").unwrap_or_default();
    for u in env::var("CHRUST_TABS")
        .unwrap_or_default()
        .split_whitespace()
    {
        b.command(&ctx, Action::Go(u.into()));
        wait(&ctx, &mut b);
        b.open(&ctx, String::new());
    }
    if !url.is_empty() {
        b.command(&ctx, Action::Go(url.clone()));
        wait(&ctx, &mut b);
    }
    s.draw(&ctx, &mut b, vec![]);
    let begin = Instant::now();
    while b.tab().view.as_ref().is_some_and(|v| v.pending_layout())
        && begin.elapsed() < Duration::from_secs(28)
    {
        thread::sleep(Duration::from_millis(280));
        s.draw(&ctx, &mut b, vec![]);
    }
    println!(
        "WAIT {:.2} pending={}",
        begin.elapsed().as_secs_f32(),
        b.tab().view.as_ref().is_some_and(|v| v.pending_layout())
    );
    thread::sleep(Duration::from_millis(if url.is_empty() {
        120
    } else {
        3600
    }));
    s.draw(&ctx, &mut b, vec![]);
    s.draw(&ctx, &mut b, vec![]);
    s.save("");
    if !url.is_empty() {
        let v = b.tab().view.as_ref().expect("no document");
        for selector in [
            "a[href]", "input", "video", "canvas", "script", "img", "iframe",
        ] {
            println!("DOM {selector} {}", v.count_nodes(selector));
        }
        if let Ok(selector) = env::var("CHRUST_TYPE") {
            if let Some(p) = v.hit_target(&selector, None) {
                s.click(&ctx, &mut b, p);
                for ch in "xadrez".chars() {
                    s.draw(&ctx, &mut b, vec![Event::Text(ch.to_string())]);
                }
                println!("TYPE {:?}", b.tab().view.as_ref().unwrap().typed(&selector));
                s.save("-type");
            } else {
                println!("TYPE no target");
            }
        }
        if url == "https://lichess.org/analysis" && env::var_os("CHRUST_CHESS").is_some() {
            // The analysis board is local. Do not create or join a game.
            println!(
                "PIECES before {}",
                b.tab().view.as_ref().unwrap().count_nodes("piece")
            );
            for y in [660., 504.] {
                s.click(&ctx, &mut b, pos2(739., y - 90.));
            }
            thread::sleep(Duration::from_millis(500));
            s.draw(&ctx, &mut b, vec![Event::PointerGone]);
            println!(
                "PIECES after {}",
                b.tab().view.as_ref().unwrap().count_nodes("piece")
            );
            s.save("-move");
        }
        let y = b.tab().view.as_ref().unwrap().scroll_y();
        s.draw(
            &ctx,
            &mut b,
            vec![
                Event::PointerMoved(pos2(880., 681.)),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., -450.),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let v = b.tab().view.as_ref().unwrap();
        println!("SCROLL {y} -> {}", v.scroll_y());
        s.draw(
            &ctx,
            &mut b,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., 900.),
                modifiers: Modifiers::NONE,
            }],
        );
        let v = b.tabs[b.idx].view.as_mut().unwrap();
        if let Ok(query) = env::var("CHRUST_FIND") {
            v.find.query = query;
            v.search(&ctx, 0);
            println!("FIND {:?} {}", v.find.query, v.find.count);
            v.find.query.clear();
            v.search(&ctx, 0);
        }
        if env::var_os("CHRUST_JS").is_some() {
            match v.toggle_script(&ctx, &b.net) {
                Err(e) => println!("JS {e}"),
                Ok(()) => {
                    let start = Instant::now();
                    while v.status.starts_with("Iniciando")
                        && start.elapsed() < Duration::from_secs(23)
                    {
                        thread::sleep(Duration::from_millis(50));
                        v.poll_script();
                    }
                    println!("JS {}", v.status);
                    s.draw(&ctx, &mut b, vec![]);
                    s.save("-js");
                }
            }
        }
        if env::var_os("CHRUST_SUBMIT").is_some() && url == "https://www.google.com/" {
            for pressed in [true, false] {
                s.draw(
                    &ctx,
                    &mut b,
                    vec![Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
            wait(&ctx, &mut b);
            s.draw(&ctx, &mut b, vec![]);
            thread::sleep(Duration::from_secs(4));
            s.draw(&ctx, &mut b, vec![]);
            println!("SUBMIT {:?}", b.tab().url());
            s.save("-submit");
        }
        if let Some(v) = b.tab().view.as_ref() {
            println!(
                "AFTER inputs={} video={} canvas={}",
                v.count_nodes("input"),
                v.count_nodes("video"),
                v.count_nodes("canvas")
            );
        }
        if let Ok(dest) = env::var("CHRUST_LINK") {
            let target = b
                .tab()
                .view
                .as_ref()
                .unwrap()
                .hit_target("a[href]", Some(&dest));
            println!("TARGET {:?} {dest}", target);
            if let Some(p) = target {
                s.click(&ctx, &mut b, p);
                wait(&ctx, &mut b);
                s.draw(&ctx, &mut b, vec![]);
                println!("CLICK {:?} {}", b.tab().url(), b.tab().view.is_some());
                if b.tab().url() == dest && b.tab().view.is_some() {
                    b.command(&ctx, Action::Back);
                    wait(&ctx, &mut b);
                    println!("BACK {:?} {}", b.tab().url(), b.tab().view.is_some());
                }
            }
        }
    }
    drop(b);
    std::fs::remove_dir_all(dir).unwrap();
}

// Isolate failures per URL. Success means acquisition finished, not that the
// site is compatible. Inspect the PNGs and logs to evaluate each interaction.
#[test]
#[ignore = "runs public site probes listed in tests/sites.tsv"]
fn suite() {
    use std::process::{Command, Stdio};
    let dir = PathBuf::from(env::var_os("CHRUST_DIR").expect("set CHRUST_DIR to a new directory"));
    std::fs::create_dir(&dir).unwrap();
    let exe = env::current_exe().unwrap();
    let mut failures = Vec::new();
    for line in include_str!("../tests/sites.tsv").lines() {
        let row: Vec<_> = line.split('\t').collect();
        let [name, url, term] = row[..] else {
            panic!("invalid TSV")
        };
        let log = std::fs::File::create(dir.join(format!("{name}.log"))).unwrap();
        let mut cmd = Command::new(&exe);
        cmd.args(["--ignored", "--exact", "live_sites::run", "--nocapture"])
            .env("CHRUST_OUT", dir.join(name))
            .env("CHRUST_URL", url)
            .env("CHRUST_FIND", term)
            .env_remove("CHRUST_TABS")
            .env_remove("CHRUST_LINK")
            .env_remove("CHRUST_TYPE")
            .env_remove("CHRUST_SUBMIT")
            .env_remove("CHRUST_CHESS")
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log));
        if name == "google" {
            cmd.env("CHRUST_TYPE", "[name=q]");
        }
        let mut child = cmd.spawn().unwrap();
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                if !status.success() {
                    failures.push(name);
                }
                break;
            }
            if start.elapsed() > Duration::from_secs(100) {
                let _ = child.kill();
                let _ = child.wait();
                failures.push(name);
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    assert!(failures.is_empty(), "Incomplete probes: {failures:?}");
}
