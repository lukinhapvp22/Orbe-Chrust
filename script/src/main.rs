// Orbe Chrust's script subprocess. Never expose a filesystem module loader to documents.
#[path = "../../src/protocol.rs"]
mod protocol;
mod token_list;
mod wasm;
use boa_engine::{
    builtins::promise::PromiseState,
    module::{Module, ModuleLoader, ModuleRequest, Referrer},
    object::{builtins::JsArray, FunctionObjectBuilder},
    property::Attribute,
    Context, JsError, JsNativeError, JsObject, JsResult, JsString, JsValue, NativeFunction, Source,
};
use protocol::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    io::{self, BufRead, Read, Write},
    path::Path,
    rc::Rc,
};
type V = JsValue;
type Obj = JsObject;
type Ctx = Context;
fn error(msg: &str) -> JsError {
    JsNativeError::typ().with_message(msg.to_owned()).into()
}
fn js(s: &str) -> V {
    JsString::from(s).into()
}
fn text(v: &V, c: &mut Ctx) -> JsResult<String> {
    Ok(v.to_string(c)?.to_std_string_escaped())
}
fn val(o: &Obj, key: &str, c: &mut Ctx) -> JsResult<V> {
    o.get(JsString::from(key), c)
}
fn prop(o: &Obj, key: &str, c: &mut Ctx) -> JsResult<String> {
    text(&val(o, key, c)?, c)
}
fn put(o: &Obj, key: &str, v: impl Into<V>, c: &mut Ctx) -> JsResult<()> {
    o.set(JsString::from(key), v, true, c).map(|_| ())
}
fn obj(c: &Ctx) -> Obj {
    Obj::with_object_proto(c.intrinsics())
}
fn native(c: &Ctx, name: &str, f: NativeFunction, ctor: bool) -> V {
    FunctionObjectBuilder::new(c.realm(), f)
        .name(JsString::from(name))
        .constructor(ctor)
        .build()
        .into()
}
fn attach(o: &Obj, c: &mut Ctx) -> JsResult<()> {
    let f = NativeFunction::from_copy_closure(|this, args, c| {
        let Some(target) = this.as_object() else {
            return Ok(V::undefined());
        };
        let Some(handler) = args.get(1).and_then(V::as_callable) else {
            return Ok(V::undefined());
        };
        let name = text(&args[0], c)?;
        if !matches!(name.as_str(), "click" | "load" | "DOMContentLoaded") {
            return Ok(V::undefined());
        }
        let key = format!("__orbe_{name}");
        let list = val(&target, &key, c)?
            .as_object()
            .and_then(|o| JsArray::from_object(o).ok())
            .map_or_else(|| JsArray::new(c), Ok)?;
        if list.length(c)? < 40 {
            list.push(handler, c)?;
            put(&target, &key, list, c)?
        }
        Ok(V::undefined())
    });
    put(
        o,
        "addEventListener",
        native(c, "addEventListener", f, false),
        c,
    )
}
fn dispatch(o: &Obj, kind: &str, target: &Obj, c: &mut Ctx) -> JsResult<()> {
    let e = obj(c);
    put(&e, "type", js(kind), c)?;
    put(&e, "target", target.clone(), c)?;
    put(&e, "currentTarget", o.clone(), c)?;
    let mut callbacks = vec![];
    if let Some(f) = val(o, &format!("on{kind}"), c)?.as_callable() {
        callbacks.push(f)
    }
    if let Some(list) = val(o, &format!("__orbe_{kind}"), c)?.as_object() {
        let count = val(&list, "length", c)?.to_length(c)?.min(40) as u32;
        for n in 0..count {
            if let Some(f) = list.get(n, c)?.as_callable() {
                callbacks.push(f)
            }
        }
    }
    for f in callbacks {
        f.call(&o.clone().into(), &[e.clone().into()], c)?;
    }
    Ok(())
}
fn selectors(doc: &Obj, els: &[Obj], c: &mut Ctx) -> JsResult<()> {
    for (name, mode) in [
        ("getElementById", 0),
        ("querySelector", 1),
        ("querySelectorAll", 2),
        ("getElementsByTagName", 3),
        ("getElementsByClassName", 4),
    ] {
        let f = NativeFunction::from_copy_closure_with_captures(
            move |_, args, items: &Vec<Obj>, c| {
                let q = text(args.first().unwrap_or(&V::undefined()), c)?;
                let mut hits = vec![];
                for el in items {
                    let found = if mode == 0 {
                        prop(el, "id", c)? == q && !q.is_empty()
                    } else if mode == 3 {
                        q == "*" || prop(el, "tagName", c)?.eq_ignore_ascii_case(&q)
                    } else if mode == 4 {
                        prop(el, "className", c)?
                            .split_ascii_whitespace()
                            .any(|s| s == q)
                    } else if let Some(id) = q.strip_prefix('#') {
                        prop(el, "id", c)? == id
                    } else if let Some(class) = q.strip_prefix('.') {
                        prop(el, "className", c)?
                            .split_ascii_whitespace()
                            .any(|s| s == class)
                    } else {
                        q == "*" || prop(el, "tagName", c)?.eq_ignore_ascii_case(&q)
                    };
                    if found {
                        if mode < 2 {
                            return Ok(el.clone().into());
                        }
                        hits.push(V::from(el.clone()))
                    }
                }
                if mode < 2 {
                    Ok(V::null())
                } else {
                    Ok(JsArray::from_iter(hits, c).into())
                }
            },
            els.to_vec(),
        );
        put(doc, name, native(c, name, f, false), c)?;
    }
    Ok(())
}
struct Dom {
    c: Ctx,
    doc: Obj,
    els: Vec<Obj>,
    previous: Vec<Element>,
    styles: Vec<(String, String, bool)>,
    title: String,
}
impl Dom {
    fn start(page: PageData) -> JsResult<(Self, Reply)> {
        let loader = Rc::new(WebModules::default());
        let mut context = Context::builder().module_loader(loader.clone()).build()?;
        let c = &mut context;
        c.runtime_limits_mut().set_loop_iteration_limit(200_000);
        c.runtime_limits_mut().set_recursion_limit(128);
        c.runtime_limits_mut().set_stack_size_limit(8192);
        let global = c.global_object();
        let doc = obj(c);
        c.register_global_property(
            JsString::from("window"),
            global.clone(),
            Attribute::READONLY,
        )?;
        c.register_global_property(JsString::from("document"), doc.clone(), Attribute::READONLY)?;
        let console = obj(c);
        for k in ["log", "debug", "warn", "info", "error"] {
            put(
                &console,
                k,
                native(
                    c,
                    k,
                    NativeFunction::from_copy_closure(|_, _, _| Ok(V::undefined())),
                    false,
                ),
                c,
            )?
        }
        put(&global, "console", console, c)?;
        let location = obj(c);
        put(&location, "href", js(&page.url), c)?;
        put(&global, "location", location.clone(), c)?;
        put(&doc, "location", location, c)?;
        put(&doc, "URL", js(&page.url), c)?;
        put(&doc, "title", js(&page.title), c)?;
        put(&doc, "readyState", js("interactive"), c)?;
        attach(&doc, c)?;
        attach(&global, c)?;
        wasm::install(c, &global)?;
        let mut els = Vec::new();
        for data in &page.elements {
            let e = obj(c);
            for (name, s) in [
                ("id", &data.id),
                ("className", &data.class),
                ("textContent", &data.text),
                ("innerText", &data.text),
                ("value", &data.value),
            ] {
                put(&e, name, js(s), c)?
            }
            put(&e, "tagName", js(&data.tag.to_ascii_uppercase()), c)?;
            put(&e, "hidden", false, c)?;
            let style = obj(c);
            for k in ["backgroundColor", "color"] {
                put(&style, k, js(""), c)?
            }
            put(&e, "style", style, c)?;
            attach(&e, c)?;
            token_list::install(&e, c)?;
            if data.tag == "body" {
                put(&doc, "body", e.clone(), c)?
            }
            if data.tag == "html" {
                put(&doc, "documentElement", e.clone(), c)?
            }
            els.push(e);
        }
        selectors(&doc, &els, c)?;
        let mut errors = 0;
        for script in page.scripts {
            if c.eval(Source::from_bytes(&script)).is_err() {
                errors += 1
            }
            if c.run_jobs().is_err() {
                errors += 1
            }
        }
        for (address, code) in page.modules {
            let path = Path::new(address.as_deref().unwrap_or(&page.url));
            let evaluated =
                Module::parse(Source::from_reader(code.as_bytes(), Some(path)), None, c)
                    .map(|module| {
                        if let Some(address) = address {
                            let mut cache = loader.modules.borrow_mut();
                            cache.entry(address).or_insert(module).clone()
                        } else {
                            module
                        }
                    })
                    .map(|module| module.load_link_evaluate(c));
            match evaluated {
                Ok(promise) => {
                    if c.run_jobs().is_err()
                        || !matches!(promise.state(), PromiseState::Fulfilled(_))
                    {
                        errors += 1;
                    }
                }
                Err(_) => errors += 1,
            }
        }
        if dispatch(&doc, "DOMContentLoaded", &doc, c).is_err() {
            errors += 1
        }
        put(&doc, "readyState", js("complete"), c)?;
        if dispatch(&global, "load", &global, c).is_err() {
            errors += 1
        }
        if c.run_jobs().is_err() {
            errors += 1
        }
        let mut dom = Dom {
            styles: vec![Default::default(); els.len()],
            c: context,
            doc,
            els,
            previous: page.elements,
            title: page.title,
        };
        let first = dom.changes(errors)?;
        Ok((dom, first))
    }
    fn click(&mut self, path: Vec<usize>) -> JsResult<Reply> {
        let mut errors = 0;
        if let Some(target) = path.first().and_then(|&id| self.els.get(id)) {
            for i in path.iter().take(32) {
                if let Some(el) = self.els.get(*i) {
                    if dispatch(el, "click", target, &mut self.c).is_err() {
                        errors += 1
                    }
                }
            }
            if dispatch(&self.doc, "click", target, &mut self.c).is_err() {
                errors += 1
            }
            if self.c.run_jobs().is_err() {
                errors += 1
            }
        }
        self.changes(errors)
    }
    fn changes(&mut self, errors: usize) -> JsResult<Reply> {
        let c = &mut self.c;
        let mut reply = Reply {
            errors,
            ..Default::default()
        };
        let title = prop(&self.doc, "title", c)?;
        if title != self.title {
            self.title = title.chars().take(160).collect();
            reply.title = Some(self.title.clone())
        }
        for (index, el) in self.els.iter().enumerate() {
            let before = &mut self.previous[index];
            let mut patch = Patch {
                index,
                ..Default::default()
            };
            let mut content = prop(el, "textContent", c)?;
            if content == before.text {
                content = prop(el, "innerText", c)?
            }
            if content != before.text {
                if content.len() > 65536 {
                    return Err(error("Texto grande demais"));
                }
                put(el, "textContent", js(&content), c)?;
                put(el, "innerText", js(&content), c)?;
                before.text = content.clone();
                patch.text = Some(content)
            }
            let class = prop(el, "className", c)?;
            if class != before.class {
                before.class = class.clone();
                patch.class = Some(class)
            }
            let (fg, bg, hide) = &mut self.styles[index];
            let hidden = val(el, "hidden", c)?.to_boolean();
            if *hide != hidden {
                *hide = hidden;
                patch.hidden = Some(hidden)
            }
            if let Some(style) = val(el, "style", c)?.as_object() {
                let f = prop(&style, "color", c)?;
                let b = prop(&style, "backgroundColor", c)?;
                if *fg != f {
                    *fg = f.clone();
                    patch.color = Some(f)
                }
                if *bg != b {
                    *bg = b.clone();
                    patch.background = Some(b)
                }
            }
            if patch.text.is_some()
                || patch.class.is_some()
                || patch.color.is_some()
                || patch.background.is_some()
                || patch.hidden.is_some()
            {
                reply.patches.push(patch)
            }
        }
        Ok(reply)
    }
}
#[derive(Default)]
struct WebModules {
    modules: RefCell<HashMap<String, Module>>,
    requests: RefCell<HashMap<(String, String), String>>,
}
fn write_message(bytes: &[u8]) -> io::Result<()> {
    let mut output = io::stdout().lock();
    output.write_all(bytes)?;
    output.flush()
}
impl ModuleLoader for WebModules {
    fn init_import_meta(self: Rc<Self>, meta: &JsObject, module: &Module, context: &mut Context) {
        if let Some(address) = module.path().and_then(Path::to_str) {
            let _ = put(meta, "url", js(address), context);
        }
    }

    async fn load_imported_module(
        self: Rc<Self>,
        referrer: Referrer,
        request: ModuleRequest,
        context: &RefCell<&mut Context>,
    ) -> JsResult<Module> {
        if !request.attributes().is_empty() {
            return Err(error("Atributos de importação indisponíveis"));
        }
        let base = referrer
            .path()
            .and_then(Path::to_str)
            .ok_or_else(|| error("Módulo sem endereço"))?;
        let key = (base.to_owned(), request.specifier().to_std_string_escaped());
        if let Some(address) = self.requests.borrow().get(&key) {
            return self
                .modules
                .borrow()
                .get(address)
                .cloned()
                .ok_or_else(|| error("Módulo indisponível"));
        }
        let mut message = serde_json::to_vec(&Reply {
            import: Some(key.clone()),
            ..Default::default()
        })
        .map_err(|_| error("Pedido inválido"))?;
        message.push(b'\n');
        if message.len() as u64 > LIMIT {
            return Err(error("Pedido grande demais"));
        }
        write_message(&message).map_err(|_| error("Canal indisponível"))?;
        let mut data = vec![];
        io::stdin()
            .lock()
            .take(LIMIT + 1)
            .read_until(b'\n', &mut data)
            .map_err(|_| error("Resposta indisponível"))?;
        if data.len() as u64 > LIMIT {
            return Err(error("Resposta grande demais"));
        }
        let Ok(Input::ModuleSource(Some((address, code)))) = serde_json::from_slice(&data) else {
            return Err(error("Importação indisponível"));
        };
        let cached = self.modules.borrow().get(&address).cloned();
        let module = if let Some(module) = cached {
            module
        } else {
            let source = Source::from_reader(code.as_bytes(), Some(Path::new(&address)));
            let module = Module::parse(source, None, &mut context.borrow_mut())?;
            self.modules
                .borrow_mut()
                .insert(address.clone(), module.clone());
            module
        };
        self.requests.borrow_mut().insert(key, address);
        Ok(module)
    }
}
fn main() {
    let mut state = None;

    loop {
        let mut bytes = vec![];
        let Ok(n) = io::stdin()
            .lock()
            .take(LIMIT + 1)
            .read_until(b'\n', &mut bytes)
        else {
            break;
        };
        if n == 0 || n as u64 > LIMIT {
            break;
        }
        let Ok(cmd) = serde_json::from_slice::<Input>(&bytes) else {
            break;
        };
        let result = match cmd {
            Input::Start(p) if state.is_none() => Dom::start(p).map(|(dom, msg)| {
                state = Some(dom);
                msg
            }),
            Input::Click(path) => {
                if let Some(dom) = state.as_mut() {
                    dom.click(path)
                } else {
                    break;
                }
            }
            _ => break,
        };
        let Ok(reply) = result else { break };
        let Ok(mut encoded) = serde_json::to_vec(&reply) else {
            break;
        };
        encoded.push(b'\n');
        if encoded.len() as u64 > LIMIT || write_message(&encoded).is_err() {
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn run(script: &str) -> (Dom, Reply) {
        Dom::start(PageData {
            title: "T".into(),
            url: "https://example.org".into(),
            scripts: vec![script.into()],
            modules: vec![],
            elements: vec![Element {
                tag: "button".into(),
                id: "btn".into(),
                class: "blue".into(),
                text: "0".into(),
                ..Default::default()
            }],
        })
        .unwrap()
    }
    #[test]
    fn inline_module_await_updates_title() {
        let (_, reply) = Dom::start(PageData {
            url: "orbe://demo".into(),
            title: "Antes".into(),
            elements: vec![],
            scripts: vec![],
            modules: vec![(
                None,
                "export const answer = await Promise.resolve(42); document.title = String(answer);"
                    .into(),
            )],
        })
        .unwrap();
        assert_eq!(reply.title.as_deref(), Some("42"));
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn class_list_updates_rendered_class_and_selectors() {
        let (_, reply) = run(r#"
            const button = document.getElementById('btn');
            button.classList.add('ready', 'ready');
            button.classList.toggle('blue', false);
            button.classList.replace('ready', 'active');
            if (!button.classList.contains('active') || button.classList.item(0) !== 'active')
                throw Error('classList');
            if (document.querySelector('.active') !== button) throw Error('selector');
            try { button.classList.add('untouched', 'bad token'); } catch {}
            if (button.classList.contains('untouched')) throw Error('partial update');
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.patches[0].class.as_deref(), Some("active"));
    }

    #[test]
    fn js_and_events() {
        let(mut d,r)=run("let n=10;const x=document.getElementById('btn');x.addEventListener('click',()=>x.textContent=String(++n));document.title='Pronto';");
        assert_eq!(r.errors, 0);
        assert_eq!(r.title.as_deref(), Some("Pronto"));
        for expected in ["11", "12"] {
            let p = d.click(vec![0]).unwrap();
            assert_eq!(p.patches[0].text.as_deref(), Some(expected))
        }
    }
    #[test]
    fn dom_ready() {
        let (_,r)=run("document.addEventListener('DOMContentLoaded',()=>{document.querySelector('.blue').style.color='#abcdef';document.title='OK';});");
        assert_eq!(r.title.as_deref(), Some("OK"));
        assert_eq!(r.patches[0].color.as_deref(), Some("#abcdef"))
    }
    #[test]
    fn promises() {
        let (_, r) = run(
            "Promise.resolve(42).then(x=>document.querySelectorAll('button')[0].textContent=x)",
        );
        assert_eq!(r.patches[0].text.as_deref(), Some("42"))
    }
    #[test]
    fn wasm() {
        let (_,r)=run("const b=new Uint8Array([0,97,115,109,1,0,0,0,1,7,1,96,2,127,127,1,127,3,2,1,0,7,7,1,3,97,100,100,0,0,10,9,1,7,0,32,0,32,1,106,11]);const m=new WebAssembly.Module(b);const i=new WebAssembly.Instance(m);document.title=String(i.exports.add(19,23));");
        assert_eq!(r.errors, 0);
        assert_eq!(r.title.as_deref(), Some("42"))
    }
    #[test]
    fn script_errors() {
        let (_, r) = run("throw new Error('erro');");
        assert_eq!(r.errors, 1)
    }
    #[test]
    fn no_host_bindings() {
        let (_, r) = run("document.title=[typeof require,typeof fetch,typeof process].join(',')");
        assert_eq!(r.title.as_deref(), Some("undefined,undefined,undefined"))
    }
}
