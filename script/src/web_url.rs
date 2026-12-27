use super::*;
use url::Url;

fn string(value: &V, c: &mut Ctx) -> JsResult<String> {
    Ok(value.to_string(c)?.to_std_string_lossy())
}
fn parse(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let input = string(args.first().ok_or_else(|| error("Missing URL"))?, c)?;
    if input.len() > 1_048_576 { return Err(error("URL too large")); }
    let parsed = if let Some(base) = args.get(1).filter(|v| !v.is_undefined()) {
        let base = string(base, c)?;
        Url::parse(&base).and_then(|url| url.join(&input))
    } else { Url::parse(&input) };
    Ok(js(parsed.map_err(|_| error("Invalid URL"))?.as_str()))
}
fn components(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let input = string(args.first().ok_or_else(|| error("Missing URL"))?, c)?;
    let url = Url::parse(&input).map_err(|_| error("Invalid URL"))?;
    let result = obj(c);
    let hostname = url.host_str().unwrap_or("");
    let port = url.port().map(|port| port.to_string()).unwrap_or_default();
    let host = if port.is_empty() { hostname.to_owned() } else { format!("{hostname}:{port}") };
    for (name, value) in [
        ("href", url.as_str().to_owned()), ("origin", url.origin().ascii_serialization()),
        ("protocol", format!("{}:", url.scheme())), ("username", url.username().to_owned()),
        ("password", url.password().unwrap_or("").to_owned()), ("host", host),
        ("hostname", hostname.to_owned()), ("port", port), ("pathname", url.path().to_owned()),
        ("search", url.query().filter(|s| !s.is_empty()).map(|s| format!("?{s}")).unwrap_or_default()),
        ("hash", url.fragment().filter(|s| !s.is_empty()).map(|s| format!("#{s}")).unwrap_or_default()),
    ] { put(&result, name, js(&value), c)?; }
    Ok(result.into())
}
fn set_component(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let current = string(args.first().ok_or_else(|| error("Missing URL"))?, c)?;
    let key = string(args.get(1).ok_or_else(|| error("Missing component"))?, c)?;
    let value = string(args.get(2).ok_or_else(|| error("Missing value"))?, c)?;
    if value.len() > 1_048_576 { return Err(error("URL component too large")); }
    let mut url = Url::parse(&current).map_err(|_| error("Invalid URL"))?;
    match key.as_str() {
        "href" => url = Url::parse(&value).map_err(|_| error("Invalid URL"))?,
        "search" => url.set_query(if value.is_empty() { None } else { Some(value.strip_prefix('?').unwrap_or(&value)) }),
        "hash" => url.set_fragment(if value.is_empty() { None } else { Some(value.strip_prefix('#').unwrap_or(&value)) }),
        "pathname" if !url.cannot_be_a_base() => url.set_path(&value),
        "username" => { let _ = url.set_username(&value); }
        "password" => { let _ = url.set_password(if value.is_empty() { None } else { Some(&value) }); }
        "protocol" => { let _ = url.set_scheme(value.strip_suffix(':').unwrap_or(&value)); }
        "hostname" => { let _ = url.set_host(Some(&value)); }
        "port" => {
            if value.is_empty() { let _ = url.set_port(None); }
            else if let Ok(port) = value.parse::<u16>() { let _ = url.set_port(Some(port)); }
        }
        "host" if !value.contains(['/', '?', '#', '@']) => {
            if let Ok(candidate) = Url::parse(&format!("{}://{value}/", url.scheme())) {
                if let Some(host) = candidate.host_str() {
                    if url.set_host(Some(host)).is_ok() {
                        let explicit_port = if value.starts_with('[') {
                            value.find(']').and_then(|end| value.get(end + 1..))
                                .and_then(|suffix| suffix.strip_prefix(':')).is_some_and(|port| !port.is_empty())
                        } else {
                            value.rsplit_once(':').is_some_and(|(_, port)| !port.is_empty())
                        };
                        if explicit_port { let _ = url.set_port(candidate.port()); }
                    }
                }
            }
        }
        _ => {}
    }
    Ok(js(url.as_str()))
}
pub(super) fn install(c: &mut Ctx, global: &Obj, params: Obj) -> JsResult<()> {
    let factory = c.eval(Source::from_bytes(include_str!("web_url.js")))?;
    let constructor = factory.as_callable().ok_or_else(|| error("URL unavailable"))?.call(
        &V::undefined(),
        &[
            native(c, "parse", NativeFunction::from_fn_ptr(parse), false),
            native(c, "components", NativeFunction::from_fn_ptr(components), false),
            native(c, "set", NativeFunction::from_fn_ptr(set_component), false),
            params.into(),
        ], c,
    )?;
    put(global, "URL", constructor, c)
}
