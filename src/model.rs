use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use url::Url;

pub const ENGINES: [&str; 3] = ["Google", "Bing", "DuckDuckGo"];
pub fn web(s: &str) -> Option<String> {
    if s.chars()
        .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    let u = Url::parse(&crate::chromium::normalize(s)).ok()?;
    (matches!(u.scheme(), "http" | "https")
        && u.has_host()
        && u.username().is_empty()
        && u.password().is_none())
    .then(|| u.to_string())
}
pub fn resolve(text: &str, engine: usize) -> Option<String> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return web(s);
    }
    let host = s.split(['/', '?', '#']).next()?;
    let local = host
        .split(':')
        .next()
        .is_some_and(|a| a.eq_ignore_ascii_case("localhost"))
        || host.starts_with("127.")
        || host.starts_with("[::1]");
    if !host.contains(char::is_whitespace) {
        if host.contains('@') || s.contains("://") {
            return None;
        }
        if local || host.contains('.') || host.starts_with('[') {
            if let Some(u) = web(&format!("{}://{}", if local { "http" } else { "https" }, s)) {
                return Some(u);
            }
        }
        if host.contains(':') && Url::parse(s).is_ok() {
            return None;
        }
    }
    let mut u = Url::parse(match engine {
        1 => "https://www.bing.com/search",
        2 => "https://html.duckduckgo.com/html/",
        _ => "https://www.google.com/search",
    })
    .ok()?;
    u.set_query(Some(&format!(
        "q={}",
        crate::chromium::query_value(s, true)
    )));
    Some(u.into())
}
pub fn domain(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Link {
    pub title: String,
    pub url: String,
}
impl Link {
    pub fn new(title: &str, url: &str) -> Self {
        Self {
            title: if title.is_empty() {
                domain(url)
            } else {
                title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(180)
                    .collect()
            },
            url: url.into(),
        }
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub bar: bool,
    pub restore: bool,
    pub engine: usize,
    pub accent: usize,
    pub show_home: bool,
    pub hide_shortcuts: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub settings: Settings,
    pub bookmarks: Vec<Link>,
    pub history: Vec<Link>,
    pub shortcuts: Option<Vec<Link>>,
    pub session: Vec<String>,
}
impl Data {
    pub fn record(&mut self, link: Link) {
        if web(&link.url).is_none() || link.url.len() > 8192 {
            return;
        }
        self.history.retain(|l| l.url != link.url);
        self.history.insert(0, link);
        self.history.truncate(1500)
    }
    pub fn star(&mut self, link: Link) {
        if self.bookmarks.iter().any(|l| l.url == link.url) {
            self.bookmarks.retain(|l| l.url != link.url)
        } else if web(&link.url).is_some() {
            self.bookmarks.push(link)
        }
    }
    pub fn suggestions(&self, query: &str) -> Vec<Link> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return vec![];
        }
        let mut out = Vec::<Link>::new();
        for l in self.bookmarks.iter().chain(&self.history) {
            if (l.title.to_lowercase().contains(&q) || l.url.to_lowercase().contains(&q))
                && !out.iter().any(|a| a.url == l.url)
            {
                out.push(l.clone())
            }
            if out.len() == 5 {
                break;
            }
        }
        out
    }
    pub fn tiles(&self) -> Vec<Link> {
        self.shortcuts.clone().unwrap_or_else(|| {
            [
                ("Guia local", crate::net::DEMO),
                ("Wikipédia", "https://pt.wikipedia.org/"),
                ("Rust", "https://www.rust-lang.org/"),
                ("Hacker News", "https://news.ycombinator.com/"),
                ("DuckDuckGo", "https://html.duckduckgo.com/html/"),
            ]
            .into_iter()
            .map(|(t, u)| Link::new(t, u))
            .collect()
        })
    }
}
pub fn read(path: &Path) -> io::Result<Data> {
    match fs::read(path.join("perfil.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Data::default()),
        Err(e) => Err(e),
    }
}
pub struct Store {
    pub data: Data,
    pub path: PathBuf,
    pub private: bool,
}
impl Store {
    pub fn change(&mut self, edit: impl FnOnce(&mut Data)) -> io::Result<()> {
        if self.private {
            edit(&mut self.data);
            return Ok(());
        }
        fs::create_dir_all(&self.path)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.path.join("perfil.lock"))?;
        lock.lock()?;
        let mut latest = read(&self.path)?;
        edit(&mut latest);
        let tmp = self.path.join("perfil.tmp");
        fs::write(&tmp, serde_json::to_vec(&latest)?)?;
        fs::rename(tmp, self.path.join("perfil.json"))?;
        self.data = latest;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn address() {
        assert_eq!(
            resolve(" example.org/a b ", 0).unwrap(),
            "https://example.org/a%20b"
        );
        assert_eq!(
            resolve("localhost:3000", 0).unwrap(),
            "http://localhost:3000/"
        );
        assert_eq!(resolve("[::1]:5173", 1).unwrap(), "http://[::1]:5173/");
        assert_eq!(
            resolve("HTTP://example.com", 0).unwrap(),
            "http://example.com/"
        );
    }
    #[test]
    fn search() {
        let x = resolve("ação & C++ #2", 0).unwrap();
        assert_eq!(
            x,
            "https://www.google.com/search?q=a%C3%A7%C3%A3o+%26+C%2B%2B+%232"
        );
        assert!(resolve("abc", 2).unwrap().contains("duckduckgo.com"));
        assert!(resolve("abc", 1).unwrap().contains("bing.com"));
    }
    #[test]
    fn schemes() {
        for x in [
            "javascript:alert(1)",
            "file:///C:/Windows",
            "data:text/html,hi",
            "https://a@b.com",
            "ftp://a.com",
            "https://",
            "   ",
        ] {
            assert_eq!(resolve(x, 0), None, "{x}")
        }
    }
    #[test]
    fn lists() {
        let mut d = Data::default();
        let a = Link::new("Teste", "https://example.net/");
        d.record(a.clone());
        d.record(a.clone());
        d.star(a.clone());
        assert_eq!(d.history.len(), 1);
        assert_eq!(d.suggestions("TEST").len(), 1);
        d.star(a);
        assert!(d.bookmarks.is_empty())
    }
    #[test]
    fn storage() {
        let path = std::env::temp_dir().join(format!("orbe-test-{}", std::process::id()));
        let mut s = Store {
            path: path.clone(),
            private: true,
            data: Data::default(),
        };
        s.change(|d| d.settings.bar = true).unwrap();
        assert!(!path.exists());
        s.private = false;
        s.change(|d| d.settings.restore = true).unwrap();
        assert!(read(&path).unwrap().settings.restore);
        assert!(!s.data.settings.bar);
        fs::write(path.join("perfil.json"), "{").unwrap();
        assert!(s.change(|_| {}).is_err());
        assert_eq!(fs::read_to_string(path.join("perfil.json")).unwrap(), "{");
        fs::remove_dir_all(path).unwrap()
    }
}

pub fn alternate_search(address: &str) -> Option<(&'static str, String)> {
    let u = Url::parse(address).ok()?;
    let (title, prefix) = match (u.host_str()?, u.path()) {
        ("www.google.com" | "www.bing.com", "/search") => (
            "Buscar no DuckDuckGo",
            "https://html.duckduckgo.com/html/?q=",
        ),
        ("html.duckduckgo.com", "/html/") => ("Buscar no Bing", "https://www.bing.com/search?q="),
        _ => return None,
    };
    let (_, q) = u
        .query_pairs()
        .find(|(k, v)| k == "q" && !v.trim().is_empty())?;
    Some((
        title,
        format!("{prefix}{}", crate::chromium::query_value(&q, true)),
    ))
}
#[test]
fn search_preserves_query_only() {
    assert!(alternate_search("https://site.example/search?q=abc").is_none());
    let (_, dest) = alternate_search("https://www.google.com/search?q=a%26b+c&other=123").unwrap();
    assert_eq!(dest, "https://html.duckduckgo.com/html/?q=a%26b+c");
}
