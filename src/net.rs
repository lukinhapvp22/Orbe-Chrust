use crate::assets::{Kind, Policy, PublicResolver};
use crate::http_port::{data_url, single_range, ByteRange};
use crate::{chromium::escape_html, model::web};
use blitz_traits::net::{AbortSignal, NetHandler, NetProvider, Request};
use eframe::egui::Context;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use url::Url;

type Task = Box<dyn FnOnce() + Send>;
#[derive(Clone)]
pub struct Network {
    agent: ureq::Agent,
    pool: SyncSender<Task>,
    external: ureq::Agent,
    navigation: SyncSender<Task>,
}
pub type Page = Result<(String, String, bool, Policy), String>;
pub const DEMO: &str = "orbe://demo";
impl Network {
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(rustls_rustcrypto::provider()));
        #[cfg(test)]
        let tls = if let Some(path) = std::env::var_os("ORBE_TEST_CA") {
            let bytes = std::fs::read(path).unwrap();
            let certs = ureq::tls::parse_pem(&bytes).filter_map(|v| {
                if let Ok(ureq::tls::PemItem::Certificate(c)) = v {
                    Some(c)
                } else {
                    None
                }
            });
            tls.root_certs(ureq::tls::RootCerts::from(certs))
        } else {
            tls
        };
        let tls = tls.build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(Duration::from_secs(18)))
            .user_agent("OrbeChrust/0.4 (Rust; Blitz)")
            .build()
            .new_agent();
        let external = ureq::Agent::with_parts(
            agent.config().clone(),
            ureq::unversioned::transport::DefaultConnector::default(),
            PublicResolver::default(),
        );
        Self {
            agent,
            external,
            pool: Self::threads(10),
            navigation: Self::threads(3),
        }
    }
    fn threads(count: usize) -> SyncSender<Task> {
        let (pool, rx) = mpsc::sync_channel::<Task>(128);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..count {
            let queue = rx.clone();
            thread::spawn(move || loop {
                let task = queue.lock().unwrap().recv();
                let Ok(task) = task else { break };
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
            });
        }
        pool
    }
    pub fn script(&self, url: &str, origin: &Url) -> Result<(String, String), String> {
        let (address, mut res) = get(&self.agent, url, Some(origin), None)?;
        if !res.status().is_success()
            || !matches!(
                res.body().mime_type(),
                Some(
                    "application/javascript"
                        | "text/javascript"
                        | "application/ecmascript"
                        | "text/ecmascript"
                )
            )
        {
            return Err("Script indisponível".into());
        }
        res.body_mut()
            .with_config()
            .limit(512 * 1024)
            .read_to_string()
            .map(|code| (address, code))
            .map_err(|e| e.to_string())
    }
    pub fn load(&self, url: String, ctx: Context) -> Receiver<Page> {
        let (tx, rx) = mpsc::channel();
        let agent = self.agent.clone();
        let _ = self.navigation.try_send(Box::new(move || {
            let result = if url == DEMO {
                Ok((
                    url,
                    include_str!("demo.txt").into(),
                    true,
                    Policy::default(),
                ))
            } else {
                page(&agent, &url)
            };
            let _ = tx.send(result);
            ctx.request_repaint()
        }));
        rx
    }
}
fn get(
    agent: &ureq::Agent,
    start: &str,
    origin: Option<&Url>,
    range: Option<ByteRange>,
) -> Result<(String, ureq::http::Response<ureq::Body>), String> {
    fetch_url(agent, start, origin, range, None)
}
fn fetch_url(
    agent: &ureq::Agent,
    start: &str,
    origin: Option<&Url>,
    range: Option<ByteRange>,
    asset: Option<(&Policy, Kind, &ureq::Agent)>,
) -> Result<(String, ureq::http::Response<ureq::Body>), String> {
    let mut address = start.to_owned();
    for _ in 0..9 {
        let full = web(&address).ok_or("Endereço HTTP inválido")?;
        let mut u = Url::parse(&full).map_err(|e| e.to_string())?;
        let cross = origin.is_some_and(|o| u.origin() != o.origin());
        if cross && !asset.is_some_and(|(policy, k, _)| policy.allows(origin.unwrap(), &u, k)) {
            return Err("Recurso externo bloqueado".into());
        }
        u.set_fragment(None);
        let mut request = if cross { asset.unwrap().2 } else { agent }.get(u.as_str());
        if let Some((_, kind, _)) = asset {
            request = request.header("Accept", kind.accept());
        }
        if let Some(r) = range {
            request = request.header("Range", r.header());
        }
        let res = request
            .header("Accept-Language", "pt-BR,pt;q=0.9,en;q=0.6")
            .call()
            .map_err(|e| e.to_string())?;
        if matches!(res.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            let loc = res
                .headers()
                .get("location")
                .and_then(|h| h.to_str().ok())
                .ok_or("Redirecionamento incompleto")?;
            let next = u.join(loc).map_err(|e| e.to_string())?;
            if u.scheme() == "https" && next.scheme() != "https" {
                return Err("Redirecionamento inseguro".into());
            }
            address = next.to_string();
            continue;
        }
        if cross {
            let kind = asset.unwrap().1;
            if !kind.check(
                &res.body().mime_type().unwrap_or("").to_ascii_lowercase(),
                origin.unwrap(),
                res.headers(),
            ) {
                return Err("Tipo externo ou política incompatível".into());
            }
            #[cfg(all(test, feature = "site-tests"))]
            println!("EXTERNAL {:?} {}", kind, u.host_str().unwrap_or(""));
        }
        return Ok((full, res));
    }
    Err("Excesso de redirecionamentos".into())
}
fn page(agent: &ureq::Agent, s: &str) -> Page {
    let (address, mut res) = get(agent, s, None, None)?;
    #[cfg(all(test, target_os = "linux", feature = "site-tests"))]
    println!(
        "HTTP {} {} {:?}",
        res.status().as_u16(),
        address,
        res.body().mime_type()
    );
    let mut policy = Policy {
        headers: res
            .headers()
            .get_all("content-security-policy")
            .iter()
            .map(|v| v.to_str().unwrap_or("default-src 'none'").to_owned())
            .collect(),
        status: res.status().as_u16(),
        blocked: false,
    };
    let encoding = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let policy_allows = !res.headers().contains_key("content-security-policy");
    let mut mime = res
        .body()
        .mime_type()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut sniffed = None;
    if mime.is_empty()
        || matches!(
            mime.as_str(),
            "unknown/unknown" | "application/unknown" | "*/*"
        )
    {
        let bytes = res
            .body_mut()
            .with_config()
            .limit(5 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let nosniff = res
            .headers()
            .get("x-content-type-options")
            .is_some_and(|s| s.as_bytes().eq_ignore_ascii_case(b"nosniff"));
        mime = if nosniff {
            "text/plain"
        } else {
            crate::mime::detect(&bytes)
        }
        .into();
        sniffed = Some(bytes)
    }
    if mime.starts_with("image/") {
        return Ok((address.clone(),format!("<style>body{{margin:0;background:#202124}}img{{max-width:100%;display:block;margin:auto}}</style><img src=\"{}\">",escape_html(&address)),false,policy));
    }
    if !mime.starts_with("text/")
        && !matches!(
            &*mime,
            "application/xhtml+xml" | "application/json" | "application/xml"
        )
    {
        return Err(format!("Formato sem visualizador nesta versão ({mime})"));
    }
    let bytes = if let Some(b) = sniffed {
        b
    } else {
        res.body_mut()
            .with_config()
            .limit(5 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?
    };
    let mut body = crate::charset::decode(&bytes, &encoding, mime == "text/html");
    policy.blocked = body.to_ascii_lowercase().split("<meta").skip(1).any(|s| {
        s.split('>')
            .next()
            .unwrap_or("")
            .contains("content-security-policy")
    });
    if !matches!(&*mime, "text/html" | "application/xhtml+xml") {
        body = format!(
            "<pre style='white-space:pre-wrap'>{}</pre>",
            escape_html(&body)
        )
    }
    Ok((address, body, policy_allows && mime == "text/html", policy))
}
pub struct Resources {
    pub policy: Policy,
    pub network: Network,
    pub origin: Url,
    pub ctx: Context,
    pub dirty: Arc<AtomicBool>,
}
fn partial(bytes: Vec<u8>, range: Option<ByteRange>) -> Result<Vec<u8>, String> {
    if let Some(r) = range {
        let bounds = r.bounds(bytes.len()).ok_or("Faixa indisponível")?;
        Ok(bytes[bounds].to_vec())
    } else {
        Ok(bytes)
    }
}
#[cfg(test)]
fn resource(
    agent: &ureq::Agent,
    url: &str,
    origin: &Url,
    signal: Option<AbortSignal>,
    range: Option<ByteRange>,
) -> Result<(String, Vec<u8>), String> {
    asset_bytes(agent, url, origin, signal, range, None)
}
fn asset_bytes(
    agent: &ureq::Agent,
    url: &str,
    origin: &Url,
    signal: Option<AbortSignal>,
    range: Option<ByteRange>,
    asset: Option<(&Policy, Kind, &ureq::Agent)>,
) -> Result<(String, Vec<u8>), String> {
    if signal.as_ref().is_some_and(|s| s.aborted()) {
        return Err("Cancelado".into());
    }
    if url.starts_with("data:") && url.len() < 3_000_000 {
        let (_, bytes) = data_url(url).ok_or("Data URL inválida")?;
        return Ok((url.to_owned(), partial(bytes, range)?));
    }
    let (dest, mut res) = fetch_url(agent, url, Some(origin), range, asset)?;
    let whole = res.status().as_u16() == 200;
    if !res.status().is_success() {
        return Err(res.status().to_string());
    }
    let bytes = res
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    Ok((dest, if whole { partial(bytes, range)? } else { bytes }))
}
impl NetProvider for Resources {
    fn fetch(&self, _id: usize, req: Request, handler: Box<dyn NetHandler>) {
        let ctx = self.ctx.clone();
        let dirty = self.dirty.clone();
        let origin = self.origin.clone();
        let agent = self.network.agent.clone();
        let url = req.url.to_string();
        let kind = Kind::infer(
            req.headers
                .get("accept")
                .is_some_and(|a| a.as_bytes().starts_with(b"text/css")),
            &req.url,
        );
        let policy = self.policy.clone();
        let external = self.network.external.clone();
        if req.method.as_str() != "GET"
            || (req.url.scheme() != "data" && !policy.allows(&origin, &req.url, kind))
        {
            handler.error(url, "Recurso externo bloqueado".into());
            dirty.store(true, Ordering::Release);
            ctx.request_repaint();
            return;
        }
        let range = if let Some(v) = req.headers.get("range") {
            let Some(r) = v.to_str().ok().and_then(single_range) else {
                handler.error(url, "Faixa inválida".into());
                dirty.store(true, Ordering::Release);
                ctx.request_repaint();
                return;
            };
            Some(r)
        } else {
            None
        };
        let shared = Arc::new(Mutex::new(Some(handler)));
        let h = shared.clone();
        let work = Box::new(move || {
            let handler = h.lock().unwrap().take().unwrap();
            match asset_bytes(
                &agent,
                &url,
                &origin,
                req.signal,
                range,
                Some((&policy, kind, &external)),
            ) {
                Ok((source, bytes)) => handler.bytes(source, bytes.into()),
                Err(e) => handler.error(url, e),
            }
            dirty.store(true, Ordering::Release);
            ctx.request_repaint()
        });
        if self.network.pool.try_send(work).is_err() {
            if let Some(h) = shared.lock().unwrap().take() {
                h.error(String::new(), "Fila cheia".into())
            }
            self.dirty.store(true, Ordering::Release);
            self.ctx.request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_url() {
        let net = Network::new();
        let origin = Url::parse("https://ex.test").unwrap();
        let (_, bytes) = resource(
            &net.agent,
            "data:text/plain,ola%20mundo",
            &origin,
            None,
            None,
        )
        .unwrap();
        assert_eq!(bytes, b"ola mundo");
        let (_, slice) = resource(
            &net.agent,
            "data:text/plain,ola%20mundo",
            &origin,
            None,
            single_range("bytes=4-"),
        )
        .unwrap();
        assert_eq!(slice, b"mundo");
        assert!(resource(&net.agent, "https://other.test/", &origin, None, None).is_err());
    }
    #[test]
    #[ignore]
    fn live() {
        let net = Network::new();
        let (url, body, _, _) = page(&net.agent, "https://example.org/").unwrap();
        assert_eq!(url, "https://example.org/");
        assert!(body.contains("Example Domain"));
        let mut view = crate::engine::View::new(&Context::default(), &net, &url, &body);
        assert_eq!(view.title(), "Example Domain");
        let frame = view.render(blitz_traits::shell::Viewport::new(
            1024,
            720,
            1.,
            blitz_traits::shell::ColorScheme::Light,
        ));
        assert!(frame
            .chunks_exact(4)
            .any(|c| c[3] > 200 && c[0] < 140 && c[1] < 140));
    }
}
#[cfg(test)]
mod loopback {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    #[test]
    fn http_redirect_then_text() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            for answer in ["302 Found\r\nLocation: /body\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                   "200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 7\r\nConnection: close\r\n\r\n<b>Rust"]{
     let(mut stream,_)=server.accept().unwrap();let mut buf=[0;4096];
     assert!(stream.read(&mut buf).unwrap()>0);
     write!(stream,"HTTP/1.1 {answer}").unwrap()
    }
        });
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .new_agent();
        let (dest, html, _, _) = page(&agent, &address).unwrap();
        handle.join().unwrap();
        assert_eq!(dest, format!("{address}/body"));
        assert!(html.contains("&lt;b&gt;Rust"))
    }
}
