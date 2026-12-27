use super::*;
use url::Url;

fn string(value: &V, c: &mut Ctx) -> JsResult<String> {
    Ok(value.to_string(c)?.to_std_string_lossy())
}
fn parse_url(args: &[V], c: &mut Ctx) -> JsResult<Option<Url>> {
    let input = string(args.first().ok_or_else(|| error("Missing URL"))?, c)?;
    if input.len() > 1_048_576 { return Err(error("URL too large")); }
    let parsed = if let Some(base) = args.get(1).filter(|v| !v.is_undefined()) {
        let base = string(base, c)?;
        if base.len() > 1_048_576 { return Err(error("URL too large")); }
        Url::parse(&base).and_then(|url| url.join(&input))
    } else { Url::parse(&input) };
    Ok(parsed.ok())
}
fn parse(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    Ok(js(parse_url(args, c)?.ok_or_else(|| error("Invalid URL"))?.as_str()))
}
fn try_parse(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    Ok(parse_url(args, c)?.map_or_else(V::null, |url| js(url.as_str())))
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
fn port_prefix(value: &str) -> Option<u16> {
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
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
        "protocol" => { let _ = url.set_scheme(value.split(':').next().unwrap_or("")); }
        "hostname" => {
            let host = value.split(['/', '?', '#', '\\']).next().unwrap_or("");
            let _ = url.set_host(Some(host));
        }
        "port" => {
            if value.is_empty() { let _ = url.set_port(None); }
            else if let Some(port) = port_prefix(&value) { let _ = url.set_port(Some(port)); }
        }
        "host" => {
            let input = value.split(['/', '?', '#', '\\']).next().unwrap_or("");
            let parts = if input.starts_with('[') {
                input.find(']').and_then(|end| {
                    let suffix = &input[end + 1..];
                    if suffix.is_empty() { Some((&input[..=end], None)) }
                    else { suffix.strip_prefix(':').map(|port| (&input[..=end], Some(port))) }
                })
            } else if let Some((host, port)) = input.split_once(':') {
                Some((host, Some(port)))
            } else { Some((input, None)) };
            if let Some((host, port)) = parts {
                if !host.contains('@') && url.set_host(Some(host)).is_ok() {
                    if let Some(port) = port.and_then(port_prefix) { let _ = url.set_port(Some(port)); }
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
            native(c, "tryParse", NativeFunction::from_fn_ptr(try_parse), false),
            params.into(),
        ], c,
    )?;
    put(global, "URL", constructor, c)
}
