// Each running document gets a fresh, short-lived interpreter process.
// Limit the IPC surface to node indices and plain values. This is not an OS sandbox.
use crate::{net::Network, protocol::*};
use blitz_html::HtmlDocument;
use blitz_traits::NodeId;
use eframe::egui::Context;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
};
use url::Url;

#[cfg(windows)]
mod windows_job {
    use std::{os::windows::io::AsRawHandle, process::Child, ptr::null};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::*,
    };
    pub struct Job(HANDLE);
    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    impl Job {
        pub fn assign(p: &Child) -> Result<Self, String> {
            // Handles are live for the duration of the call. Closing the only job
            // handle on Drop also terminates the child if the browser goes away.
            unsafe {
                let handle = CreateJobObjectW(null(), null());
                if handle.is_null() {
                    return Err("Não foi possível criar o limite de processo.".into());
                }
                let job = Self(handle);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    | JOB_OBJECT_LIMIT_PROCESS_MEMORY
                    | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
                info.BasicLimitInformation.ActiveProcessLimit = 1;
                info.ProcessMemoryLimit = 256 * 1024 * 1024;
                if SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of_val(&info) as u32,
                ) == 0
                    || AssignProcessToJobObject(handle, p.as_raw_handle()) == 0
                {
                    return Err("Não foi possível limitar o processo JavaScript.".into());
                }
                Ok(job)
            }
        }
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub struct Bridge {
    ids: Vec<NodeId>,
    tx: SyncSender<Vec<usize>>,
    rx: Receiver<Result<Reply, String>>,
}
struct Program {
    page: PageData,
    source: Vec<Script>,
    network: Network,
    origin: Url,
}
enum Script {
    Inline(String),
    Module(String),
    External { url: String, module: bool },
}
fn launch_path() -> Result<std::path::PathBuf, String> {
    #[cfg(test)]
    if let Some(path) = std::env::var_os("ORBE_TEST_WORKER") {
        return Ok(path.into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(exe.with_file_name(if cfg!(windows) {
        "orbe-chrust-script.exe"
    } else {
        "orbe-chrust-script"
    }))
}
fn resolve_import(origin: &Url, base: &str, specifier: &str) -> Option<Url> {
    let base = Url::parse(base).ok()?;
    if base.origin() != origin.origin() || specifier.trim() != specifier {
        return None;
    }
    let absolute = Url::parse(specifier).ok();
    if absolute.is_none()
        && !["./", "../", "/"]
            .iter()
            .any(|prefix| specifier.starts_with(prefix))
    {
        return None;
    }
    let url = absolute.or_else(|| base.join(specifier).ok())?;
    (matches!(url.scheme(), "http" | "https")
        && url.origin() == origin.origin()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}
fn supervise(
    mut program: Program,
    events: Receiver<Vec<usize>>,
    updates: mpsc::Sender<Result<Reply, String>>,
    ctx: &Context,
) -> Result<(), String> {
    let mut skipped = 0;
    for script in program.source {
        match script {
            Script::Module(s) => program.page.modules.push((None, s)),
            Script::Inline(s) => program.page.scripts.push(s),
            Script::External { url, module } => match program.network.script(&url, &program.origin)
            {
                Ok((address, code)) if module => program.page.modules.push((Some(address), code)),
                Ok((_, code)) => program.page.scripts.push(code),
                Err(_) => skipped += 1,
            },
        }
    }
    let mut cmd = Command::new(launch_path()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut proc = Process(
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Mantenha o executável orbe-chrust-script na pasta do Orbe Chrust.")?,
    );
    #[cfg(windows)]
    let _job = windows_job::Job::assign(&proc.0)?;
    let mut writer = proc.0.stdin.take().ok_or("Canal indisponível")?;
    let mut reader = BufReader::new(proc.0.stdout.take().ok_or("Canal indisponível")?);
    let (request, inbox) = mpsc::sync_channel::<Vec<u8>>(1);
    let (outbox, response) = mpsc::sync_channel(1);
    let network = program.network;
    let origin = program.origin;
    thread::spawn(move || {
        let mut budget = 24;
        while let Ok(buf) = inbox.recv() {
            if writer.write_all(&buf).and_then(|_| writer.flush()).is_err() {
                return;
            }
            loop {
                let mut line = vec![];
                let Ok(n) = reader.by_ref().take(LIMIT + 1).read_until(b'\n', &mut line) else {
                    return;
                };
                if n == 0 || n as u64 > LIMIT {
                    return;
                }
                let Ok(reply) = serde_json::from_slice::<Reply>(&line) else {
                    return;
                };
                if let Some((base, specifier)) = reply.import {
                    if budget == 0 {
                        return;
                    }
                    budget -= 1;
                    let script = resolve_import(&origin, &base, &specifier)
                        .and_then(|url| network.script(url.as_str(), &origin).ok());
                    let Ok(mut message) = serde_json::to_vec(&Input::ModuleSource(script)) else {
                        return;
                    };
                    message.push(b'\n');
                    if message.len() as u64 > LIMIT
                        || writer
                            .write_all(&message)
                            .and_then(|_| writer.flush())
                            .is_err()
                    {
                        return;
                    }
                } else {
                    if outbox.send(reply).is_err() {
                        return;
                    }
                    break;
                }
            }
        }
    });
    let mut next = Input::Start(program.page);
    loop {
        let mut buf = serde_json::to_vec(&next).map_err(|_| "Falha na mensagem")?;
        buf.push(b'\n');
        if buf.len() as u64 > LIMIT {
            return Err("Página grande demais para o modo JavaScript.".into());
        }
        request
            .send(buf)
            .map_err(|_| "Interpretador indisponível.")?;
        let mut reply = response
            .recv_timeout(Duration::from_secs(3))
            .map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => "JavaScript excedeu 3 segundos.",
                _ => "O interpretador foi encerrado.",
            })?;
        reply.errors += skipped;
        skipped = 0;
        if updates.send(Ok(reply)).is_err() {
            break;
        }
        ctx.request_repaint();
        let Ok(click) = events.recv() else { break };
        next = Input::Click(click)
    }
    Ok(())
}
impl Bridge {
    pub fn start(
        doc: &HtmlDocument,
        base: &Url,
        network: &Network,
        ctx: &Context,
        title: String,
    ) -> Result<Self, String> {
        if !matches!(base.scheme(), "https" | "orbe")
            && !matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        {
            return Err("O modo de scripts requer HTTPS ou página local.".into());
        }
        let select = |s: &str| {
            doc.query_selector_all(s)
                .map_err(|_| "Seletor inválido".to_owned())
        };
        for id in select("meta[http-equiv]")? {
            if doc
                .get_node(id)
                .and_then(|n| n.attr("http-equiv".into()))
                .is_some_and(|v| v.eq_ignore_ascii_case("content-security-policy"))
            {
                return Err("Scripts desativados em páginas com política CSP.".into());
            }
        }
        let mut source = vec![];
        let mut ext = 0;
        for id in select("script")?.iter().take(32) {
            let Some(n) = doc.get_node(*id) else { continue };
            let kind = n
                .attr("type".into())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let module = kind == "module";
            if !module
                && !matches!(
                    kind.as_str(),
                    "" | "text/javascript"
                        | "application/javascript"
                        | "application/ecmascript"
                        | "text/ecmascript"
                )
            {
                continue;
            }
            if let Some(src) = n.attr("src".into()) {
                if ext >= 3 || n.attr("integrity".into()).is_some() || src.trim().is_empty() {
                    continue;
                }
                if let Ok(url) = base.join(src) {
                    if url.origin() == base.origin() && matches!(url.scheme(), "https" | "http") {
                        source.push(Script::External {
                            url: url.into(),
                            module,
                        });
                        ext += 1
                    }
                }
            } else {
                let text = n.text_content();
                if !text.trim().is_empty() {
                    source.push(if module {
                        Script::Module(text)
                    } else {
                        Script::Inline(text)
                    })
                }
            }
        }
        if source.is_empty() {
            return Err("Nenhum script compatível nesta página.".into());
        }
        let mut elements = vec![];
        let mut ids = vec![];
        let mut sum = 0;
        for id in select("*")?.iter().take(800) {
            let Some(n) = doc.get_node(*id) else { continue };
            let Some(el) = n.element_data() else { continue };
            let tag = el.name.local.to_string();
            if matches!(
                tag.as_str(),
                "script"
                    | "style"
                    | "link"
                    | "meta"
                    | "head"
                    | "iframe"
                    | "object"
                    | "embed"
                    | "base"
            ) {
                continue;
            }
            let attr = |k: &str| {
                n.attr(k.into())
                    .unwrap_or("")
                    .chars()
                    .take(256)
                    .collect::<String>()
            };
            let text = if matches!(tag.as_str(), "html" | "body") {
                String::new()
            } else {
                n.text_content().chars().take(2048).collect()
            };
            sum += text.len();
            if sum > 524288 {
                break;
            }
            elements.push(Element {
                tag,
                id: attr("id"),
                class: attr("class"),
                text,
                value: String::new(),
            });
            ids.push(*id)
        }
        let page = PageData {
            elements,
            title,
            url: base.to_string(),
            scripts: vec![],
            modules: vec![],
        };
        let program = Program {
            page,
            source,
            network: network.clone(),
            origin: base.clone(),
        };
        let (tx, events) = mpsc::sync_channel(4);
        let (updates, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            if let Err(e) = supervise(program, events, updates.clone(), &ctx) {
                let _ = updates.send(Err(e));
                ctx.request_repaint()
            }
        });
        Ok(Self { ids, tx, rx })
    }
    pub fn click(&self, doc: &HtmlDocument, id: NodeId) {
        let mut path = vec![];
        let mut node = doc.get_node(id);
        while let Some(n) = node {
            if let Some(i) = self.ids.iter().position(|k| *k == n.id) {
                path.push(i)
            }
            if path.len() == 32 {
                break;
            }
            node = n.parent_node()
        }
        if !path.is_empty() {
            let _ = self.tx.try_send(path);
        }
    }
    pub fn poll(&self, doc: &mut HtmlDocument) -> Option<Result<(Option<String>, usize), String>> {
        let reply = match self.rx.try_recv() {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return Some(Err(e)),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => return Some(Err("Interpretador desconectado.".into())),
        };
        for change in reply.patches.into_iter().take(800) {
            let Some(&id) = self.ids.get(change.index) else {
                continue;
            };
            if doc.get_node(id).is_none() {
                continue;
            }
            let mut m = doc.mutate();
            if let Some(s) = change.text.filter(|s| s.len() <= 65536) {
                m.remove_and_drop_all_children(id);
                let child = m.create_text_node(&s);
                m.append_children(id, &[child]);
            }
            if let Some(s) = change.class.filter(|s| s.len() < 2048) {
                let name = markup5ever::QualName::new(None, markup5ever::ns!(), "class".into());
                m.set_attribute(id, name, &s)
            }
            for (key, v) in [
                ("color", change.color),
                ("background-color", change.background),
            ] {
                if let Some(value) = v.filter(|v| {
                    v.len() <= 64
                        && v.chars()
                            .all(|c| c.is_ascii_alphanumeric() || "#,. ()%".contains(c))
                }) {
                    if value.is_empty() {
                        m.remove_style_property(id, key)
                    } else {
                        m.set_style_property(id, key, &value)
                    }
                }
            }
            if let Some(hidden) = change.hidden {
                if hidden {
                    m.set_style_property(id, "display", "none")
                } else {
                    m.remove_style_property(id, "display")
                }
            }
        }
        Some(Ok((
            reply
                .title
                .map(|t| t.chars().filter(|c| !c.is_control()).take(160).collect()),
            reply.errors,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER and a loopback connection"]
    fn loads_external_module() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = Url::parse(&format!("http://{}/", server.local_addr().unwrap())).unwrap();
        std::thread::spawn(move || {
            for (path, js) in [
                ("/main.js", "import { n } from './lib/value.js'; document.title = String(await Promise.resolve(n));"),
                ("/lib/value.js", "export { n } from '../answer.js';"),
                ("/answer.js", "export const n = 42;"),
            ] {
                let (mut stream, _) = server.accept().unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(&stream);
                reader.read_line(&mut request).unwrap();
                assert!(request.starts_with(&format!("GET {path} ")));
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" { break }
                }
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{js}", js.len()).unwrap();
            }
        });
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<script type=module src=/main.js></script>",
            Default::default(),
        );
        let bridge = Bridge::start(
            &doc,
            &address,
            &network,
            &Context::default(),
            "Inicial".into(),
        )
        .unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap(), (Some("42".into()), 0));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn rejects_busy_document() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<title>Teste</title><script>while (true) { }</script>",
            Default::default(),
        );
        let b = Bridge::start(
            &doc,
            &Url::parse("https://example.org/").unwrap(),
            &network,
            &ctx,
            "Teste".into(),
        )
        .unwrap();
        let begin = std::time::Instant::now();
        loop {
            if let Some(r) = b.poll(&mut doc) {
                assert!(r.is_err() || r.unwrap().1 > 0);
                break;
            }
            assert!(begin.elapsed() < Duration::from_secs(6));
            thread::sleep(Duration::from_millis(20))
        }
    }
}
