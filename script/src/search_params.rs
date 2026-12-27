use super::*;

fn scalar(value: &V, c: &mut Ctx) -> JsResult<String> {
    Ok(value.to_string(c)?.to_std_string_lossy())
}

fn parse(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let query = scalar(args.first().unwrap_or(&V::undefined()), c)?;
    if query.len() > 1_048_576 { return Err(error("Query too large")); }
    let query = query.strip_prefix('?').unwrap_or(&query);
    let mut pairs = Vec::new();
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if pairs.len() >= 20_000 { return Err(error("Too many query parameters")); }
        pairs.push(JsArray::from_iter([js(&name), js(&value)], c).into());
    }
    Ok(JsArray::from_iter(pairs, c).into())
}

fn serialize(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let pairs = args.first().and_then(V::as_object).ok_or_else(|| error("Invalid parameters"))?;
    let count = val(&pairs, "length", c)?.to_length(c)?;
    if count > 20_000 { return Err(error("Too many query parameters")); }
    let mut output = url::form_urlencoded::Serializer::new(String::new());
    let mut size = 0;
    for index in 0..count as u32 {
        let pair = pairs.get(index, c)?.as_object().ok_or_else(|| error("Invalid pair"))?;
        let name = scalar(&pair.get(0, c)?, c)?;
        let value = scalar(&pair.get(1, c)?, c)?;
        size += name.len() + value.len();
        if size > 1_048_576 { return Err(error("Query too large")); }
        output.append_pair(&name, &value);
    }
    Ok(js(&output.finish()))
}

pub(super) fn install(c: &mut Ctx, global: &Obj) -> JsResult<Obj> {
    let scalar_function = NativeFunction::from_copy_closure(|_, args, c| {
        Ok(js(&scalar(args.first().unwrap_or(&V::undefined()), c)?))
    });
    let factory = c.eval(Source::from_bytes(include_str!("search_params.js")))?;
    let api = factory.as_callable().ok_or_else(|| error("URLSearchParams unavailable"))?.call(
        &V::undefined(),
        &[
            native(c, "parse", NativeFunction::from_fn_ptr(parse), false),
            native(c, "serialize", NativeFunction::from_fn_ptr(serialize), false),
            native(c, "scalar", scalar_function, false),
        ],
        c,
    )?;
    let api = api.as_object().ok_or_else(|| error("URLSearchParams unavailable"))?;
    put(global, "URLSearchParams", val(&api, "constructor", c)?, c)?;
    Ok(api)
}
