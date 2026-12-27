// Cross-origin subresources. No site list. Only fetch public HTTPS destinations.
// No Cookie, Authorization or Referer from the document is passed to this client.
use std::net::IpAddr;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::NextTimeout,
};
use url::{Host, Url};
#[derive(Debug, Default)]
pub struct PublicResolver(DefaultResolver);
impl Resolver for PublicResolver {
    fn resolve(
        &self,
        u: &ureq::http::Uri,
        cfg: &ureq::config::Config,
        t: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.0.resolve(u, cfg, t)?;
        // In CONNECT mode the configured proxy resolves the remote host.
        let proxy = cfg
            .proxy()
            .is_some_and(|p| p.uri().authority() == u.authority());
        if !proxy && addrs.iter().any(|a| !public_ip(a.ip())) {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(addrs)
    }
}
fn public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b == 0xdb8 || b < 0x200))
        }
    }
}
fn public_name(u: &Url) -> bool {
    match u.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name.contains('.')
                && ![
                    ".local",
                    ".localhost",
                    ".internal",
                    ".lan",
                    ".home.arpa",
                    ".invalid",
                    ".test",
                    ".onion",
                ]
                .iter()
                .any(|s| name.ends_with(s))
        }
        Some(Host::Ipv4(ip)) => public_ip(ip.into()),
        Some(Host::Ipv6(ip)) => public_ip(ip.into()),
        None => false,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Style,
    Image,
    Font,
}
impl Kind {
    pub fn infer(style: bool, u: &Url) -> Self {
        if style {
            Self::Style
        } else if ["woff", "woff2", "ttf", "otf"].contains(
            &u.path()
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
        ) {
            Self::Font
        } else {
            Self::Image
        }
    }
    pub fn accept(self) -> &'static str {
        match self {
            Self::Style => "text/css,*/*;q=0.1",
            Self::Image => "image/webp,image/png,image/jpeg,image/svg+xml,image/*;q=0.8,*/*;q=0.1",
            Self::Font => "font/woff2,font/woff,*/*;q=0.1",
        }
    }
    pub fn check(self, mime: &str, origin: &Url, h: &ureq::http::HeaderMap) -> bool {
        let header = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or("");
        if matches!(
            header("cross-origin-resource-policy"),
            "same-origin" | "same-site"
        ) {
            return false;
        }
        match self {
            Self::Style => mime == "text/css",
            Self::Image => matches!(
                mime,
                "image/png"
                    | "image/jpeg"
                    | "image/webp"
                    | "image/gif"
                    | "image/bmp"
                    | "image/svg+xml"
                    | "image/x-icon"
                    | "image/vnd.microsoft.icon"
            ),
            Self::Font => {
                matches!(
                    mime,
                    "font/woff" | "font/woff2" | "font/ttf" | "font/otf" | "application/font-woff"
                ) && matches!(header("access-control-allow-origin"),v if v=="*"||v==origin.origin().ascii_serialization())
            }
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct Policy {
    pub headers: Vec<String>,
    pub blocked: bool,
    pub status: u16,
}
impl Policy {
    pub fn allows(&self, origin: &Url, to: &Url, kind: Kind) -> bool {
        if to.username() != "" || to.password().is_some() {
            return false;
        }
        if to.origin() == origin.origin() {
            return true;
        }
        if self.blocked
            || !matches!(origin.scheme(), "https" | "http")
            || to.scheme() != "https"
            || to.port().is_some()
            || !public_name(to)
        {
            return false;
        }
        self.headers
            .iter()
            .flat_map(|s| s.split(','))
            .all(|rule| source_allowed(rule, to, kind))
    }
}
// A conservative subset of CSP host sources, applied to additional network origins.
fn source_allowed(rule: &str, to: &Url, kind: Kind) -> bool {
    let names: &[&str] = match kind {
        Kind::Style => &["style-src-elem", "style-src", "default-src"],
        Kind::Font => &["font-src", "default-src"],
        Kind::Image => &["img-src", "default-src"],
    };
    for name in names {
        for directive in rule.split(';') {
            let mut parts = directive.split_ascii_whitespace();
            if !parts.next().is_some_and(|k| k.eq_ignore_ascii_case(name)) {
                continue;
            }
            return parts.any(|s| {
                let s = s.to_ascii_lowercase();
                if s == "*" || s == "https:" {
                    return true;
                }
                let v = s.strip_prefix("https://").unwrap_or(&s);
                let v = v.strip_suffix(":443").unwrap_or(v);
                let host = to.host_str().unwrap_or("");
                v == host
                    || v.strip_prefix("*.")
                        .is_some_and(|suffix| host.ends_with(&format!(".{suffix}")))
            });
        }
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }
    #[test]
    fn unrelated_origins() {
        let origin = url("https://blog.autor.example/");
        let dst = url("https://outro.example/logo.png");
        let mut p = Policy::default();
        assert!(p.allows(&origin, &dst, Kind::Image));
        p.blocked = true;
        assert!(!p.allows(&origin, &dst, Kind::Image));
        assert!(p.allows(&origin, &origin, Kind::Style));
    }
    #[test]
    fn private_destinations() {
        for v in [
            "http://other.example",
            "https://127.0.0.1",
            "https://[::ffff:127.0.0.1]",
            "https://10.2.1.4",
            "https://[::1]",
            "https://169.254.169.254",
            "https://printer.local",
            "https://user@foo.example",
            "https://foo.example:8443",
            "https://100.64.0.1",
            "https://host",
        ] {
            assert!(
                !Policy::default().allows(&url("https://origin.example"), &url(v), Kind::Image),
                "{v}"
            )
        }
    }
    #[test]
    fn policies_intersect() {
        let mut p=Policy{headers:vec!["default-src 'none'; img-src *.cdn.example; style-src https:;style-src-elem a.cdn.example".into()],..Default::default()};
        let a = url("https://site.example");
        let b = url("https://b.cdn.example/file");
        assert!(p.allows(&a, &b, Kind::Image));
        assert!(!p.allows(&a, &b, Kind::Style));
        assert!(!p.allows(&a, &b, Kind::Font));
        assert!(!p.allows(&a, &url("https://notcdn.example"), Kind::Image));
        p.headers.push("img-src 'self'".into());
        assert!(!p.allows(&a, &b, Kind::Image));
    }
    #[test]
    fn content_types() {
        let mut h = ureq::http::HeaderMap::new();
        let o = url("https://site.example");
        assert!(!Kind::Style.check("text/html", &o, &h));
        assert!(!Kind::Image.check("application/javascript", &o, &h));
        assert!(!Kind::Font.check("font/woff2", &o, &h));
        h.insert("access-control-allow-origin", "*".parse().unwrap());
        assert!(Kind::Font.check("font/woff2", &o, &h));
        h.insert(
            "cross-origin-resource-policy",
            "same-origin".parse().unwrap(),
        );
        assert!(!Kind::Style.check("text/css", &o, &h))
    }
}
