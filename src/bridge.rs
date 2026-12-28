// Each running document gets a fresh, short-lived interpreter process.
// Limit the IPC surface to node indices and plain values. This is not an OS sandbox.
use crate::{net::Network, protocol::*};
use blitz_html::HtmlDocument;
use blitz_traits::NodeId;
use eframe::egui::Context;
use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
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
    events: std::cell::RefCell<EventQueue>,
    event_error: std::cell::RefCell<Option<String>>,
    rx: Receiver<Result<Reply, String>>,
    values: std::cell::RefCell<Vec<Option<String>>>,
    checks: std::cell::RefCell<Vec<Option<bool>>>,
    pending_values: std::cell::RefCell<Vec<Option<(u64, String)>>>,
    pending_checks: std::cell::RefCell<Vec<Option<(u64, bool)>>>,
    last_edit: std::cell::RefCell<Vec<u64>>,
    last_check_edit: std::cell::RefCell<Vec<u64>>,
    sequence: std::cell::Cell<u64>,
    outcome: std::cell::Cell<Option<(u64, bool, Option<(NodeId, Option<NodeId>, bool)>)>>,
    timer_due: std::cell::Cell<Option<Instant>>,
    timer_pending: std::cell::Cell<Option<u64>>,
    timer_context: Context,
}
struct EventQueue {
    tx: SyncSender<Input>,
    pending: VecDeque<Input>,
}
impl EventQueue {
    fn flush(&mut self) -> Result<(), String> {
        while let Some(event) = self.pending.pop_front() {
            match self.tx.try_send(event) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(event)) => {
                    self.pending.push_front(event);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err("Interpretador indisponível.".into());
                }
            }
        }
        Ok(())
    }
    fn enqueue(&mut self, event: Input) -> Result<(), String> {
        self.flush()?;
        if self.pending.len() >= 128 {
            return Err("Muitos eventos aguardando o interpretador JavaScript.".into());
        }
        self.pending.push_back(event);
        self.flush()
    }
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
pub(crate) fn disabled_for_click(doc: &HtmlDocument, id: NodeId) -> bool {
    let Some(target) = doc.get_node(id) else { return false };
    let Some(element) = target.element_data() else { return false };
    let disabled = markup5ever::LocalName::from("disabled");
    if element.can_be_disabled() && element.has_attr(disabled.clone()) { return true; }
    if !matches!(element.name.local.as_ref(), "button" | "fieldset" | "input" | "select" | "textarea") {
        return false;
    }
    let mut ancestor = target.parent_node();
    while let Some(node) = ancestor {
        if node.element_data().is_some_and(|element| &*element.name.local == "fieldset" && element.has_attr(disabled.clone())) {
            let first_legend = node.children.iter().filter_map(|id| doc.get_node(*id))
                .find(|child| child.element_data().is_some_and(|element| &*element.name.local == "legend"));
            let mut path = Some(target);
            let mut in_legend = false;
            while let Some(current) = path {
                if first_legend.is_some_and(|legend| legend.id == current.id) { in_legend = true; break; }
                if current.id == node.id { break; }
                path = current.parent_node();
            }
            if !in_legend { return true; }
        }
        ancestor = node.parent_node();
    }
    false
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
    events: Receiver<Input>,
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
        let Ok(event) = events.recv() else { break };
        next = event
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
            if !module && (n.attr("nomodule".into()).is_some()
                || (!kind.is_empty() && !crate::mime::is_javascript_mime(&kind))) {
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
        let mut indices = HashMap::new();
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
            let is_check = tag == "input" && n.attr("type".into())
                .is_some_and(|kind| kind.eq_ignore_ascii_case("checkbox") || kind.eq_ignore_ascii_case("radio"));
            let checked = is_check.then(|| el.checkbox_input_checked().unwrap_or_else(|| n.attr("checked".into()).is_some()));
            let value = el.text_input_data()
                .map(|input| input.editor.raw_text().chars().take(65536).collect())
                .unwrap_or_else(|| {
                    if tag == "textarea" {
                        n.text_content().chars().take(65536).collect()
                    } else if tag == "input" {
                        n.attr("value".into()).unwrap_or(if is_check { "on" } else { "" }).chars().take(65536).collect()
                    } else {
                        String::new()
                    }
                });
            sum += value.len();
            let mut attributes = Vec::new();
            for attribute in n.attrs().unwrap_or(&[]).iter().take(128) {
                if attribute.name.ns != markup5ever::ns!() { continue; }
                let name = attribute.name.local.to_string();
                let value = attribute.value.to_string();
                if name.len() > 256 || value.len() > 4096 { continue; }
                sum += name.len() + value.len();
                if sum > 524288 { break; }
                attributes.push((name, value));
            }
            if sum > 524288 {
                break;
            }
            let parent = n.parent_node()
                .and_then(|parent| indices.get(&parent.id).copied());
            let mut previous = None;
            let mut adjacent = false;
            if let Some(parent_node) = n.parent_node() {
                for child_id in &parent_node.children {
                    if *child_id == n.id { break; }
                    if doc.get_node(*child_id).is_some_and(|child| child.is_element()) {
                        adjacent = false;
                        if let Some(index) = indices.get(child_id) {
                            previous = Some(*index);
                            adjacent = true;
                        }
                    }
                }
            }
            elements.push(Element {
                tag,
                parent,
                previous,
                adjacent,
                attributes,
                id: attr("id"),
                class: attr("class"),
                text,
                value,
                checked,
            });
            indices.insert(*id, ids.len());
            ids.push(*id)
        }
        let values = elements.iter().map(|element| {
            matches!(element.tag.as_str(), "input" | "textarea")
                .then(|| element.value.clone())
        }).collect();
        let checks = elements.iter().map(|element| element.checked).collect();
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
        let timer_context = ctx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            if let Err(e) = supervise(program, events, updates.clone(), &ctx) {
                let _ = updates.send(Err(e));
                ctx.request_repaint()
            }
        });
        let pending_values = vec![None; ids.len()];
        let pending_checks = vec![None; ids.len()];
        let last_edit = vec![0; ids.len()];
        let last_check_edit = vec![0; ids.len()];
        Ok(Self { ids, events: std::cell::RefCell::new(EventQueue { tx, pending: VecDeque::new() }), event_error: std::cell::RefCell::new(None), rx, values: std::cell::RefCell::new(values), checks: std::cell::RefCell::new(checks), pending_values: std::cell::RefCell::new(pending_values), pending_checks: std::cell::RefCell::new(pending_checks), last_edit: std::cell::RefCell::new(last_edit), last_check_edit: std::cell::RefCell::new(last_check_edit), sequence: std::cell::Cell::new(0), outcome: std::cell::Cell::new(None), timer_due: std::cell::Cell::new(None), timer_pending: std::cell::Cell::new(None), timer_context })
    }
    pub fn click(&self, doc: &HtmlDocument, id: NodeId) -> Option<u64> {
        if disabled_for_click(doc, id) { return None; }
        self.send_event(doc, Some(id), 0, None)
    }
    pub fn input(&self, doc: &HtmlDocument, id: NodeId) {
        let _ = self.send_event(doc, Some(id), 1, None);
    }
    pub fn change(&self, doc: &HtmlDocument, id: NodeId) {
        let _ = self.send_event(doc, Some(id), 3, None);
    }
    pub fn submit(&self, doc: &HtmlDocument, form: NodeId, submitter: Option<NodeId>) -> Option<u64> {
        if !self.ids.contains(&form) { return None; }
        self.send_event(doc, Some(form), 2, submitter.and_then(|submitter| self.ids.iter().position(|id| *id == submitter)))
    }
    pub fn take_outcome(&self) -> Option<(u64, bool, Option<(NodeId, Option<NodeId>, bool)>)> { self.outcome.take() }
    fn send_event(&self, doc: &HtmlDocument, id: Option<NodeId>, kind: u8, submitter: Option<usize>) -> Option<u64> {
        let mut path = vec![];
        let mut node = id.and_then(|id| doc.get_node(id));
        while let Some(n) = node {
            if let Some(i) = self.ids.iter().position(|k| *k == n.id) {
                path.push(i)
            }
            if path.len() == 32 {
                break;
            }
            node = n.parent_node()
        }
        if !path.is_empty() || kind == 4 {
            let sequence = self.sequence.get().saturating_add(1);
            self.sequence.set(sequence);
            let mut changed = Vec::new();
            let mut changed_checks = Vec::new();
            let mut size = 0;
            let mut values = self.values.borrow_mut();
            let mut checks = self.checks.borrow_mut();
            for (index, id) in self.ids.iter().enumerate() {
                if checks[index].is_some() {
                    if let Some(checked) = doc.get_node(*id).and_then(|node| node.element_data()).and_then(|element| element.checkbox_input_checked()) {
                        if checks[index] != Some(checked) {
                            self.last_check_edit.borrow_mut()[index] = sequence;
                            changed_checks.push((index, checked));
                        }
                    }
                }
                if values[index].is_none() { continue; }
                let Some(input) = doc.get_node(*id).and_then(|node| node.element_data())
                    .and_then(|element| element.text_input_data()) else { continue };
                let current = input.editor.raw_text();
                if values[index].as_deref() != Some(current) {
                    self.last_edit.borrow_mut()[index] = sequence;
                    if size + current.len() <= 100_000 {
                        size += current.len();
                        changed.push((index, current.to_owned()));
                    }
                }
            }
            let event = match kind {
                1 => Input::InputWithValues { path, values: changed.clone(), checks: changed_checks.clone(), sequence },
                2 => Input::SubmitWithValues { path, values: changed.clone(), checks: changed_checks.clone(), sequence, submitter },
                3 => Input::ChangeWithValues { path, values: changed.clone(), checks: changed_checks.clone(), sequence },
                4 => Input::TimerTick { values: changed.clone(), checks: changed_checks.clone(), sequence },
                _ => Input::ClickWithValues { path, values: changed.clone(), checks: changed_checks.clone(), sequence },
            };
            match self.events.borrow_mut().enqueue(event) {
                Ok(()) => {
                    for (index, value) in changed {
                        values[index] = Some(value);
                    }
                    for (index, checked) in changed_checks { checks[index] = Some(checked); }
                    return Some(sequence);
                }
                Err(error) => {
                    *self.event_error.borrow_mut() = Some(error);
                }
            }
        }
        None
    }
    fn apply_pending_values(&self, doc: &mut HtmlDocument) -> bool {
        let mut pending = self.pending_values.borrow_mut();
        let mut applied = false;
        for (index, slot) in pending.iter_mut().enumerate() {
            let Some((sequence, value)) = slot.as_ref() else { continue };
            if *sequence < self.last_edit.borrow()[index] {
                *slot = None;
                continue;
            }
            let id = self.ids[index];
            let has_editor = doc.get_node(id).and_then(|node| node.element_data())
                .and_then(|element| element.text_input_data()).is_some();
            if !has_editor { continue; }
            doc.with_text_input(id, |mut driver| {
                driver.select_all();
                driver.insert_or_replace_selection(value);
                driver.move_to_text_end();
            });
            self.values.borrow_mut()[index] = Some(value.clone());
            *slot = None;
            applied = true;
        }
        applied
    }
    fn apply_pending_checks(&self, doc: &mut HtmlDocument) -> bool {
        let mut pending = self.pending_checks.borrow_mut();
        let mut applied = false;
        for (index, slot) in pending.iter_mut().enumerate() {
            let Some((sequence, checked)) = *slot else { continue };
            if sequence < self.last_check_edit.borrow()[index] { *slot = None; continue; }
            let id = self.ids[index];
            if doc.get_node(id).and_then(|node| node.element_data())
                .and_then(|element| element.checkbox_input_checked()).is_none() { continue; }
            doc.snapshot_node_and(id, stylo_dom::ElementState::CHECKED, |node| {
                if let Some(element) = node.element_data_mut() { element.set_checkbox_input_checked(checked); }
                node.mark_ancestors_dirty();
            });
            self.checks.borrow_mut()[index] = Some(checked);
            *slot = None;
            applied = true;
        }
        applied
    }
    pub fn poll(&self, doc: &mut HtmlDocument) -> Option<Result<(Option<String>, usize), String>> {
        if let Some(error) = self.event_error.borrow_mut().take() {
            return Some(Err(error));
        }
        if let Err(error) = self.events.borrow_mut().flush() {
            return Some(Err(error));
        }
        if self.timer_pending.get().is_none() && self.timer_due.get().is_some_and(|due| due <= Instant::now()) {
            self.timer_due.set(None);
            if let Some(sequence) = self.send_event(doc, None, 4, None) { self.timer_pending.set(Some(sequence)); }
        }
        let applied = self.apply_pending_values(doc) | self.apply_pending_checks(doc);
        let reply = match self.rx.try_recv() {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return Some(Err(e)),
            Err(mpsc::TryRecvError::Empty) => return applied.then_some(Ok((None, 0))),
            Err(_) => return Some(Err("Interpretador desconectado.".into())),
        };
        if self.timer_pending.get() == Some(reply.sequence) { self.timer_pending.set(None); }
        if self.timer_pending.get().is_none() {
            let delay = reply.timer_delay_ms.map(Duration::from_millis);
            self.timer_due.set(delay.map(|delay| Instant::now() + delay));
            if let Some(delay) = delay { self.timer_context.request_repaint_after(delay.max(Duration::from_millis(1))); }
        }
        let submission = reply.submission.and_then(|submission| {
            self.ids.get(submission.form).copied().map(|form| (form, submission.submitter.and_then(|index| self.ids.get(index).copied()), submission.canceled))
        });
        self.outcome.set(Some((reply.sequence, reply.default_prevented, submission)));
        for change in reply.patches.into_iter().take(800) {
            let Some(&id) = self.ids.get(change.index) else {
                continue;
            };
            if doc.get_node(id).is_none() {
                continue;
            }
            if let Some(value) = change.value.filter(|s| s.len() <= 65536) {
                if reply.sequence >= self.last_edit.borrow()[change.index] {
                    self.pending_values.borrow_mut()[change.index] = Some((reply.sequence, value));
                }
            }
            if let Some(checked) = change.checked {
                if self.checks.borrow()[change.index].is_some() && reply.sequence >= self.last_check_edit.borrow()[change.index] {
                    self.pending_checks.borrow_mut()[change.index] = Some((reply.sequence, checked));
                }
            }
            // The renderer's attribute mutator can change checkedness even when
            // the control's current state is dirty. Apply the attribute first,
            // then preserve the live state until an explicit checked patch arrives.
            let checked_before = if change.attributes.iter().take(128).any(|(name, value)| {
                name == "checked" && value.as_ref().is_none_or(|value| value.len() <= 4096)
            }) {
                doc.get_node(id).and_then(|node| node.element_data())
                    .and_then(|element| element.checkbox_input_checked())
            } else { None };
            let mut m = doc.mutate();
            if let Some(s) = change.text.filter(|s| s.len() <= 65536) {
                m.remove_and_drop_all_children(id);
                let child = m.create_text_node(&s);
                m.append_children(id, &[child]);
            }
            for (attribute, value) in [("id", change.id), ("class", change.class)] {
                if let Some(s) = value.filter(|s| s.len() < 2048) {
                    let name = markup5ever::QualName::new(None, markup5ever::ns!(), attribute.into());
                    m.set_attribute(id, name, &s)
                }
            }
            for (attribute, value) in change.attributes.into_iter().take(128) {
                let mut chars = attribute.chars();
                if attribute.len() > 256 || !chars.next().is_some_and(|ch| ch.is_alphabetic() || ch == '_')
                    || !chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')) { continue; }
                let name = markup5ever::QualName::new(None, markup5ever::ns!(), attribute.into());
                match value {
                    Some(value) if value.len() <= 4096 => m.set_attribute(id, name, &value),
                    None => m.clear_attribute(id, name),
                    _ => {}
                }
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
                let name = markup5ever::QualName::new(None, markup5ever::ns!(), "hidden".into());
                if hidden {
                    m.set_attribute(id, name, "")
                } else {
                    m.clear_attribute(id, name)
                }
            }
            drop(m);
            if let Some(checked) = checked_before {
                let current = doc.get_node(id).and_then(|node| node.element_data())
                    .and_then(|element| element.checkbox_input_checked());
                if current.is_some_and(|current| current != checked) {
                    doc.snapshot_node_and(id, stylo_dom::ElementState::CHECKED, |node| {
                        if let Some(element) = node.element_data_mut() { element.set_checkbox_input_checked(checked); }
                        node.mark_ancestors_dirty();
                    });
                }
            }
        }
        self.apply_pending_values(doc);
        self.apply_pending_checks(doc);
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
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn script_types_and_nomodule_follow_supported_execution() {
        let ctx = Context::default();
        let net = Network::new();
        let doc = HtmlDocument::from_html(r#"
            <script>document.title = 'classic';</script>
            <script nomodule>document.title = 'unexpected';</script>
            <script type="text/javascript1.5">document.title += ':legacy';</script>
            <script type="application/json">document.title = 'unexpected';</script>
            <script type="text/javascript; charset=utf-8">document.title = 'unexpected';</script>
            <script type="module" nomodule>document.title += ':module';</script>
        "#, Default::default());
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &net, &ctx, "".into()).unwrap();
        let mut doc = doc;
        for _ in 0..250 {
            if let Some(result) = bridge.poll(&mut doc) {
                let (title, errors) = result.unwrap();
                assert_eq!(errors, 0);
                assert_eq!(title.as_deref(), Some("classic:legacy:module"));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Scripts não responderam");
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn ready_state_changes_reach_page_script() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<script>let states=[document.readyState];document.addEventListener('readystatechange',()=>states.push(document.readyState));window.addEventListener('load',()=>document.title=states.join(','));</script>",
            Default::default(),
        );
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &network, &ctx, "Teste".into()).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap(), (Some("loading,interactive,complete".into()), 0));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    fn disabled_fieldsets_respect_first_legend_and_nested_ancestors() {
        let doc = HtmlDocument::from_html(
            "<fieldset disabled><p>text</p><legend><button id=first>First</button></legend><legend><button id=second>Second</button></legend><button id=normal>Normal</button><fieldset disabled><legend><button id=nested>Nested</button></legend></fieldset></fieldset>",
            Default::default(),
        );
        let find = |selector| doc.query_selector(selector).unwrap().unwrap();
        assert!(!disabled_for_click(&doc, find("#first")));
        assert!(disabled_for_click(&doc, find("#second")));
        assert!(disabled_for_click(&doc, find("#normal")));
        assert!(disabled_for_click(&doc, find("#nested")));
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn fieldset_disabled_clicks_respect_legend_and_reenable() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<fieldset id=group disabled><p>text</p><legend><button id=first>First</button></legend><legend><button id=second>Second</button></legend><button id=normal>Normal</button></fieldset><script>document.getElementById('normal').addEventListener('click',()=>document.title='normal');document.getElementById('second').addEventListener('click',()=>document.title='second');document.getElementById('first').addEventListener('click',()=>{document.getElementById('group').disabled=false;document.title='enabled';});</script>",
            Default::default(),
        );
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &network, &ctx, "Teste".into()).unwrap();
        let wait = |doc: &mut HtmlDocument| {
            let start = std::time::Instant::now();
            loop {
                if let Some(result) = bridge.poll(doc) { return result.unwrap(); }
                assert!(start.elapsed() < Duration::from_secs(8));
                thread::sleep(Duration::from_millis(20));
            }
        };
        assert_eq!(wait(&mut doc).1, 0);
        let normal = doc.query_selector("#normal").unwrap().unwrap();
        let second = doc.query_selector("#second").unwrap().unwrap();
        let first = doc.query_selector("#first").unwrap().unwrap();
        bridge.click(&doc, normal);
        bridge.click(&doc, second);
        bridge.click(&doc, first);
        assert_eq!(wait(&mut doc), (Some("enabled".into()), 0));
        bridge.click(&doc, normal);
        assert_eq!(wait(&mut doc), (Some("normal".into()), 0));
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn disabled_control_click_is_ignored_until_enabled() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<button id=disabled disabled>Disabled</button><button id=enabled>Enable</button><script>const d=document.getElementById('disabled');d.addEventListener('click',()=>document.title='clicked');document.getElementById('enabled').addEventListener('click',()=>{d.disabled=false;document.title='enabled';});</script>",
            Default::default(),
        );
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &network, &ctx, "Teste".into()).unwrap();
        let wait = |doc: &mut HtmlDocument| {
            let start = std::time::Instant::now();
            loop {
                if let Some(result) = bridge.poll(doc) { return result.unwrap(); }
                assert!(start.elapsed() < Duration::from_secs(8));
                thread::sleep(Duration::from_millis(20));
            }
        };
        assert_eq!(wait(&mut doc).1, 0);
        let disabled = doc.query_selector("#disabled").unwrap().unwrap();
        let enabled = doc.query_selector("#enabled").unwrap().unwrap();
        bridge.click(&doc, disabled);
        bridge.click(&doc, enabled);
        assert_eq!(wait(&mut doc), (Some("enabled".into()), 0));
        assert_eq!(doc.get_node(disabled).unwrap().attr("disabled".into()), None);
        bridge.click(&doc, disabled);
        assert_eq!(wait(&mut doc), (Some("clicked".into()), 0));
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn script_unhides_without_overwriting_inline_display() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<div id=target style='display: none' hidden>content</div><script>const e = document.getElementById('target'); if (!e.hidden) throw Error('initial'); e.hidden = false; if (e.hasAttribute('hidden')) throw Error('reflection');</script>",
            Default::default(),
        );
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &network, &ctx, "Teste".into()).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap().1, 0);
                let id = doc.query_selector("#target").unwrap().unwrap();
                let node = doc.get_node(id).unwrap();
                assert_eq!(node.attr("hidden".into()), None);
                assert_eq!(node.attr("style".into()), Some("display: none"));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn descendant_selectors_follow_document_tree() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<head><title id=skipped-parent>title</title></head><body><section id=root><div><button id=target data-test=ok disabled>Go</button></div><i id=a></i> text <i id=b></i><script></script><button id=c></button></section><button id=outside>Other</button><script>if (document.querySelector('html > #skipped-parent')) throw Error('skipped parent'); const root = document.getElementById('root'); const b = root.querySelector('#root > div button[data-test^=o][data-test$=k][disabled]'); if (!b.matches('#root button[data-test*=K i]') || b.closest('section') !== root || root.querySelector('#outside') !== null || !document.querySelector('#a + #b') || document.querySelector('#b + #c') || !document.querySelector('#a ~ #c') || b.getAttribute('DATA-TEST') !== 'ok' || !b.disabled) throw Error('selector methods'); b.setAttribute('data-added', 'yes'); b.disabled = false; if (b.hasAttribute('disabled')) throw Error('disabled reflection'); document.title = b.parentElement.parentElement.id + ':' + b.id;</script></body>",
            Default::default(),
        );
        let bridge = Bridge::start(&doc, &Url::parse("https://example.org/").unwrap(), &network, &ctx, "Teste".into()).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap(), (Some("root:target".into()), 0));
                let target = doc.query_selector("#target").unwrap().unwrap();
                let node = doc.get_node(target).unwrap();
                assert_eq!(node.attr("data-added".into()), Some("yes"));
                assert_eq!(node.attr("disabled".into()), None);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    fn event_queue_preserves_order_when_channel_is_full() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut queue = EventQueue { tx, pending: VecDeque::new() };
        for index in 0..3 {
            queue.enqueue(Input::Click(vec![index])).unwrap();
        }
        for index in 0..3 {
            match rx.recv().unwrap() {
                Input::Click(path) => assert_eq!(path, vec![index]),
                _ => panic!("unexpected event"),
            }
            queue.flush().unwrap();
        }
        assert!(queue.pending.is_empty());
    }
    #[test]
    fn event_queue_reports_overflow_and_disconnect() {
        let (tx, rx) = mpsc::sync_channel(0);
        let mut queue = EventQueue { tx, pending: VecDeque::new() };
        for _ in 0..128 {
            queue.enqueue(Input::Click(vec![0])).unwrap();
        }
        assert!(queue.enqueue(Input::Click(vec![1])).is_err());
        drop(rx);
        assert!(queue.flush().is_err());
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn script_reads_initial_form_values() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<input id=field value='hello'><textarea id=area>world</textarea><script>document.title = document.getElementById('field').value + ' ' + document.getElementById('area').value;</script>",
            Default::default(),
        );
        let bridge = Bridge::start(
            &doc,
            &Url::parse("https://example.org/").unwrap(),
            &network,
            &ctx,
            "Teste".into(),
        ).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap(), (Some("hello world".into()), 0));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    #[ignore = "requires ORBE_TEST_WORKER"]
    fn script_id_changes_reach_rendered_document() {
        let ctx = Context::default();
        let network = Network::new();
        let mut doc = HtmlDocument::from_html(
            "<button id=old>Button</button><script>document.getElementById('old').id = 'new';</script>",
            Default::default(),
        );
        let bridge = Bridge::start(
            &doc,
            &Url::parse("https://example.org/").unwrap(),
            &network,
            &ctx,
            "Teste".into(),
        ).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = bridge.poll(&mut doc) {
                assert_eq!(result.unwrap().1, 0);
                assert!(doc.query_selector("#old").unwrap().is_none());
                assert!(doc.query_selector("#new").unwrap().is_some());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(20));
        }
    }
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
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/x-javascript; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{js}", js.len()).unwrap();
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
