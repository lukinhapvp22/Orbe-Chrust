use super::*;
use encoding_rs::Encoding;
use std::borrow::Cow;

const MAX_BYTES: usize = 2 * 1024 * 1024;

fn range_error(message: &str) -> JsError {
    JsNativeError::range()
        .with_message(message.to_owned())
        .into()
}

fn string(value: &V, c: &mut Ctx) -> JsResult<String> {
    Ok(value.to_string(c)?.to_std_string_lossy())
}

fn byte_array(bytes: &[u8], c: &mut Ctx) -> JsResult<V> {
    let constructor = val(&c.global_object(), "Uint8Array", c)?
        .as_object()
        .ok_or_else(|| error("Uint8Array unavailable"))?;
    let array = constructor.construct(&[V::new(bytes.len() as u32)], None, c)?;
    for (index, byte) in bytes.iter().enumerate() {
        put(&array, &index.to_string(), *byte, c)?;
    }
    Ok(array.into())
}

fn encode(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let input = string(args.first().unwrap_or(&V::undefined()), c)?;
    if input.len() > MAX_BYTES {
        return Err(error("Encoded text is too large"));
    }
    byte_array(input.as_bytes(), c)
}

fn encode_into(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let input = string(args.first().unwrap_or(&V::undefined()), c)?;
    let destination = args
        .get(1)
        .and_then(V::as_object)
        .ok_or_else(|| error("Expected Uint8Array"))?;
    let length = val(&destination, "length", c)?.to_length(c)? as usize;
    if length > MAX_BYTES {
        return Err(error("Destination is too large"));
    }
    let mut read = 0;
    let mut written = 0;
    for character in input.chars() {
        let mut bytes = [0; 4];
        let encoded = character.encode_utf8(&mut bytes).as_bytes();
        if written + encoded.len() > length {
            break;
        }
        for byte in encoded {
            put(&destination, &written.to_string(), *byte, c)?;
            written += 1;
        }
        read += character.len_utf16();
    }
    let result = obj(c);
    put(&result, "read", read, c)?;
    put(&result, "written", written, c)?;
    Ok(result.into())
}

fn get_encoding(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let label = string(
        args.first()
            .ok_or_else(|| error("Missing encoding label"))?,
        c,
    )?;
    let encoding = Encoding::for_label(label.trim().as_bytes())
        .ok_or_else(|| range_error("Unsupported text encoding"))?;
    if encoding.name() == "replacement" {
        return Err(range_error("Unsupported text encoding"));
    }
    Ok(js(&encoding.name().to_ascii_lowercase()))
}

fn bytes(value: &V, c: &mut Ctx) -> JsResult<Vec<u8>> {
    let array = value
        .as_object()
        .ok_or_else(|| error("Expected a byte array"))?;
    let length = val(&array, "length", c)?.to_length(c)? as usize;
    if length > MAX_BYTES {
        return Err(error("Input byte array is too large"));
    }
    (0..length)
        .map(|index| {
            val(&array, &index.to_string(), c)?
                .to_u32(c)
                .map(|byte| byte as u8)
        })
        .collect()
}

fn decode(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let label = string(
        args.first()
            .ok_or_else(|| error("Missing encoding label"))?,
        c,
    )?;
    let encoding =
        Encoding::for_label(label.as_bytes()).ok_or_else(|| error("Unsupported text encoding"))?;
    let fatal = args.get(1).is_some_and(V::to_boolean);
    let ignore_bom = args.get(2).is_some_and(V::to_boolean);
    let input = bytes(args.get(3).unwrap_or(&V::undefined()), c)?;
    let (output, had_errors): (Cow<'_, str>, bool) = encoding.decode_without_bom_handling(&input);
    if fatal && had_errors {
        return Err(error("The encoded data was not valid"));
    }
    let decoded = if !ignore_bom {
        output.strip_prefix('\u{feff}').unwrap_or(&output)
    } else {
        &output
    };
    Ok(js(decoded))
}

pub(super) fn install(c: &mut Ctx, global: &Obj) -> JsResult<()> {
    let factory = c.eval(Source::from_bytes(include_str!("text_encoding.js")))?;
    let api = factory
        .as_callable()
        .ok_or_else(|| error("Text encoding unavailable"))?
        .call(
            &V::undefined(),
            &[
                native(
                    c,
                    "encoding label",
                    NativeFunction::from_fn_ptr(get_encoding),
                    false,
                ),
                native(c, "encode", NativeFunction::from_fn_ptr(encode), false),
                native(
                    c,
                    "encodeInto",
                    NativeFunction::from_fn_ptr(encode_into),
                    false,
                ),
                native(c, "decode", NativeFunction::from_fn_ptr(decode), false),
            ],
            c,
        )?;
    let api = api
        .as_object()
        .ok_or_else(|| error("Text encoding unavailable"))?;
    put(global, "TextEncoder", val(&api, "TextEncoder", c)?, c)?;
    put(global, "TextDecoder", val(&api, "TextDecoder", c)?, c)
}
