// Orbe Chrust's script subprocess. Never expose a filesystem module loader to documents.
#[path = "../../src/protocol.rs"]
mod protocol;
mod token_list;
mod wasm;
mod search_params;
mod web_url;
mod forms;
mod events;
mod timers;
mod microtasks;
mod text_encoding;
use boa_engine::{
    builtins::promise::PromiseState,
    module::{Module, ModuleLoader, ModuleRequest, Referrer},
    object::{builtins::JsArray, FunctionObjectBuilder},
    property::{Attribute, PropertyDescriptor},
    Context, JsError, JsNativeError, JsObject, JsResult, JsString, JsValue, NativeFunction, Source,
};
use protocol::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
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
fn read_attribute(element: &Obj, name: &str, c: &mut Ctx) -> JsResult<Option<String>> {
    let stored = val(element, "__orbe_attributes", c)?.as_object()
        .ok_or_else(|| error("Invalid element receiver"))?;
    let name = name.to_ascii_lowercase();
    let original = val(&stored, &name, c)?;
    if original.is_undefined() { Ok(None) } else { Ok(Some(text(&original, c)?)) }
}
fn validate_attribute_name(name: &str) -> JsResult<()> {
    let mut chars = name.chars();
    if name.len() > 256 || !chars.next().is_some_and(|ch| ch.is_alphabetic() || ch == '_')
        || !chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')) {
        return Err(error("Invalid attribute name"));
    }
    Ok(())
}
fn sync_radio_group(element: &Obj, c: &mut Ctx) -> JsResult<()> {
    let update = val(element, "__orbe_radio_select", c)?;
    if let Some(update) = update.as_callable() { update.call(&element.clone().into(), &[], c)?; }
    Ok(())
}
fn mutate_attribute(element: &Obj, name: &str, value: Option<&str>, c: &mut Ctx) -> JsResult<()> {
    let stored = val(element, "__orbe_attributes", c)?.as_object()
        .ok_or_else(|| error("Invalid element receiver"))?;
    let changes = val(element, "__orbe_attribute_changes", c)?.as_object()
        .and_then(|o| JsArray::from_object(o).ok())
        .ok_or_else(|| error("Invalid element receiver"))?;
    let order = val(element, "__orbe_attribute_order", c)?.as_object()
        .and_then(|o| JsArray::from_object(o).ok())
        .ok_or_else(|| error("Invalid element receiver"))?;
    validate_attribute_name(name)?;
    if changes.length(c)? >= 128 { return Err(error("Too many attribute changes")); }
    if value.is_some_and(|value| value.len() > 4096) { return Err(error("Attribute value too large")); }
    let present = !val(&stored, name, c)?.is_undefined();
    if value.is_some() && !present {
        order.push(js(name), c)?;
    } else if value.is_none() && present {
        let mut remaining = Vec::new();
        for i in 0..order.length(c)? {
            let key = order.get(i as u32, c)?;
            if text(&key, c)? != name { remaining.push(key); }
        }
        put(element, "__orbe_attribute_order", JsArray::from_iter(remaining, c), c)?;
    }
    if let Some(value) = value {
        put(&stored, name, js(value), c)?;
    } else {
        stored.delete_property_or_throw(JsString::from(name), c)?;
    }
    if name == "checked" && !val(element, "__orbe_checked", c)?.is_undefined()
        && !val(element, "__orbe_checked_dirty", c)?.to_boolean() {
        put(element, "__orbe_checked", value.is_some(), c)?;
    }
    if val(element, "__orbe_input_value", c)?.is_string()
        && !val(element, "__orbe_value_dirty", c)?.to_boolean()
        && matches!(name, "value" | "type")
    {
        let new_value = if name == "value" {
            if let Some(value) = value { forms::sanitize_input_value(element, value, c)? } else { input_value_default(element, c)? }
        } else if read_attribute(element, "value", c)?.is_none() {
            input_value_default(element, c)?
        } else {
            forms::sanitize_input_value(element, &read_attribute(element, "value", c)?.unwrap_or_default(), c)?
        };
        put(element, "__orbe_input_value", js(&new_value), c)?;
    }
    if matches!(name, "checked" | "name" | "type" | "form") && val(element, "__orbe_checked", c)?.to_boolean() {
        sync_radio_group(element, c)?;
    }
    changes.push(js(name), c)?;
    Ok(())
}
fn install_attributes(element: &Obj, attributes: &[(String, String)], c: &mut Ctx) -> JsResult<()> {
    let stored = Obj::with_null_proto();
    let mut order = Vec::new();
    for (name, value) in attributes {
        if val(&stored, name, c)?.is_undefined() { order.push(js(name)); }
        put(&stored, name, js(value), c)?;
    }
    // Some snapshots contain the reflected fields even when the attribute list was truncated.
    for (attribute, property) in [("id", "id"), ("class", "className")] {
        if val(&stored, attribute, c)?.is_undefined() {
            let value = prop(element, property, c)?;
            if !value.is_empty() { put(&stored, attribute, js(&value), c)?; order.push(js(attribute)); }
        }
    }
    put(element, "__orbe_attributes", stored, c)?;
    put(element, "__orbe_attribute_order", JsArray::from_iter(order, c), c)?;
    put(element, "__orbe_attribute_changes", JsArray::new(c)?, c)?;
    for (method, has) in [("getAttribute", false), ("hasAttribute", true)] {
        let f = NativeFunction::from_copy_closure_with_captures(|this, args, has, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let name = text(args.first().unwrap_or(&V::undefined()), c)?;
            let value = read_attribute(&element, &name, c)?;
            Ok(if *has { value.is_some().into() } else { value.map_or_else(V::null, |v| js(&v)) })
        }, has);
        put(element, method, native(c, method, f, false), c)?;
    }
    for (method, names) in [("getAttributeNames", true), ("hasAttributes", false)] {
        let f = NativeFunction::from_copy_closure_with_captures(|this, _, names, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let order = val(&element, "__orbe_attribute_order", c)?.as_object()
                .and_then(|o| JsArray::from_object(o).ok())
                .ok_or_else(|| error("Invalid element receiver"))?;
            let count = order.length(c)?;
            if *names {
                let mut keys = Vec::new();
                for index in 0..count { keys.push(order.get(index as u32, c)?); }
                Ok(JsArray::from_iter(keys, c).into())
            } else { Ok((count != 0).into()) }
        }, names);
        put(element, method, native(c, method, f, false), c)?;
    }
    for (method, remove) in [("setAttribute", false), ("removeAttribute", true)] {
        let f = NativeFunction::from_copy_closure_with_captures(|this, args, remove, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let name = text(args.first().unwrap_or(&V::undefined()), c)?.to_ascii_lowercase();
            let value = if *remove { None } else {
                Some(text(args.get(1).unwrap_or(&V::undefined()), c)?)
            };
            mutate_attribute(&element, &name, value.as_deref(), c)?;
            Ok(V::undefined())
        }, remove);
        put(element, method, native(c, method, f, false), c)?;
    }
    let toggle = NativeFunction::from_copy_closure(|this, args, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        let name = text(args.first().ok_or_else(|| error("Missing attribute name"))?, c)?.to_ascii_lowercase();
        validate_attribute_name(&name)?;
        let present = read_attribute(&element, &name, c)?.is_some();
        let enabled = args.get(1).filter(|value| !value.is_undefined()).map_or(!present, V::to_boolean);
        if enabled != present {
            mutate_attribute(&element, &name, if enabled { Some("") } else { None }, c)?;
        }
        Ok(enabled.into())
    });
    put(element, "toggleAttribute", native(c, "toggleAttribute", toggle, false), c)?;
    let getter = NativeFunction::from_copy_closure(|this, _, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        let value = read_attribute(&element, "hidden", c)?;
        Ok(match value {
            Some(value) if value.eq_ignore_ascii_case("until-found") => js("until-found"),
            Some(_) => true.into(),
            None => false.into(),
        })
    });
    let setter = NativeFunction::from_copy_closure(|this, args, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        let undefined = V::undefined();
        let value = args.first().unwrap_or(&undefined);
        let until_found = value.as_string().is_some() && text(value, c)?.eq_ignore_ascii_case("until-found");
        mutate_attribute(&element, "hidden", if until_found { Some("until-found") } else if value.to_boolean() { Some("") } else { None }, c)?;
        Ok(V::undefined())
    });
    let descriptor = PropertyDescriptor::builder()
        .get(native(c, "get hidden", getter, false))
        .set(native(c, "set hidden", setter, false))
        .enumerable(true).configurable(true).build();
    element.define_property_or_throw(JsString::from("hidden"), descriptor, c)?;
    Ok(())
}
fn install_form_booleans(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<()> {
    for (property, code, applies) in [
        ("disabled", 0_u8, matches!(tag, "button" | "fieldset" | "input" | "optgroup" | "option" | "select" | "textarea")),
        ("required", 1, matches!(tag, "input" | "select" | "textarea")),
        ("readOnly", 2, matches!(tag, "input" | "textarea")),
        ("multiple", 3, matches!(tag, "input" | "select")),
        ("defaultChecked", 4, tag == "input"),
        ("noValidate", 5, tag == "form"),
        ("formNoValidate", 6, matches!(tag, "button" | "input")),
    ] {
        if !applies { continue; }
        let attribute = |code| match code { 0 => "disabled", 1 => "required", 2 => "readonly", 3 => "multiple", 4 => "checked", 5 => "novalidate", _ => "formnovalidate" };
        let getter = NativeFunction::from_copy_closure_with_captures(move |this, _, code, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            Ok(read_attribute(&element, attribute(*code), c)?.is_some().into())
        }, code);
        let setter = NativeFunction::from_copy_closure_with_captures(move |this, args, code, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let enabled = args.first().is_some_and(V::to_boolean);
            mutate_attribute(&element, attribute(*code), if enabled { Some("") } else { None }, c)?;
            Ok(V::undefined())
        }, code);
        let descriptor = PropertyDescriptor::builder()
            .get(native(c, property, getter, false))
            .set(native(c, property, setter, false))
            .enumerable(true).configurable(true).build();
        element.define_property_or_throw(JsString::from(property), descriptor, c)?;
    }
    Ok(())
}
fn install_reflected_strings(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<()> {
    let location = val(&c.global_object(), "location", c)?.as_object().ok_or_else(|| error("Location unavailable"))?;
    let base_url = prop(&location, "href", c)?;
    for (property, attribute, applies) in [
        ("id", "id", true),
        ("className", "class", true),
        ("title", "title", true),
        ("lang", "lang", true),
        ("name", "name", matches!(tag, "button" | "form" | "input" | "select" | "textarea")),
        ("defaultValue", "value", tag == "input"),
        ("formAction", "formaction", matches!(tag, "button" | "input")),
        ("formMethod", "formmethod", matches!(tag, "button" | "input")),
        ("formEnctype", "formenctype", matches!(tag, "button" | "input")),
        ("formTarget", "formtarget", matches!(tag, "button" | "input")),
        ("placeholder", "placeholder", matches!(tag, "input" | "textarea")),
        ("type", "type", matches!(tag, "button" | "input")),
        ("htmlFor", "for", tag == "label"),
    ] {
        if !applies { continue; }
        let attribute = attribute.to_owned();
        let getter = NativeFunction::from_copy_closure_with_captures(|this, _, (attribute, tag, base_url): &(String, String, String), c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let mut value = read_attribute(&element, attribute, c)?;
            if value.is_none() {
                let form_attribute = match attribute.as_str() {
                    "formaction" => Some("action"), "formmethod" => Some("method"),
                    "formenctype" => Some("enctype"), "formtarget" => Some("target"), _ => None,
                };
                if let (Some(form_attribute), Some(form)) = (form_attribute, val(&element, "form", c)?.as_object()) {
                    value = read_attribute(&form, form_attribute, c)?;
                }
            }
            let value = if attribute == "formaction" {
                let raw = value.unwrap_or_else(|| base_url.clone());
                url::Url::parse(base_url).ok().and_then(|base| base.join(&raw).ok())
                    .map(|url| url.to_string()).unwrap_or_else(|| base_url.clone())
            } else if attribute == "formmethod" {
                match value.unwrap_or_else(|| "get".into()).to_ascii_lowercase().as_str() {
                    "get" => "get".into(), "post" => "post".into(), "dialog" => "dialog".into(), _ => "get".into(),
                }
            } else if attribute == "formenctype" {
                match value.unwrap_or_else(|| "application/x-www-form-urlencoded".into()).to_ascii_lowercase().as_str() {
                    "multipart/form-data" => "multipart/form-data".into(), "text/plain" => "text/plain".into(),
                    "application/x-www-form-urlencoded" => "application/x-www-form-urlencoded".into(),
                    _ => "application/x-www-form-urlencoded".into(),
                }
            } else if attribute == "type" && tag == "input" {
                forms::input_type(&element, c)?
            } else if attribute == "type" && tag == "button" {
                let value = value.unwrap_or_else(|| "submit".into()).to_ascii_lowercase();
                if matches!(value.as_str(), "submit" | "reset" | "button") { value } else { "submit".into() }
            } else { value.unwrap_or_default() };
            Ok(js(&value))
        }, (attribute.clone(), tag.to_owned(), base_url.clone()));
        let setter = NativeFunction::from_copy_closure_with_captures(|this, args, attribute, c| {
            let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
            let value = text(args.first().unwrap_or(&V::undefined()), c)?;
            mutate_attribute(&element, attribute, Some(&value), c)?;
            Ok(V::undefined())
        }, attribute);
        let descriptor = PropertyDescriptor::builder()
            .get(native(c, property, getter, false)).set(native(c, property, setter, false))
            .enumerable(true).configurable(true).build();
        element.define_property_or_throw(JsString::from(property), descriptor, c)?;
    }
    Ok(())
}
fn input_value_default(element: &Obj, c: &mut Ctx) -> JsResult<String> {
    match forms::input_type(element, c)?.as_str() {
        "checkbox" | "radio" => Ok("on".into()),
        "range" => forms::range_default_value(element, c),
        "color" => Ok("#000000".into()),
        _ => Ok(String::new()),
    }
}
fn install_input_value(element: &Obj, initial: &str, c: &mut Ctx) -> JsResult<()> {
    let attribute_value = read_attribute(element, "value", c)?;
    let value = if !initial.is_empty() { initial.to_owned() }
        else if let Some(value) = attribute_value { forms::sanitize_input_value(element, &value, c)? }
        else { input_value_default(element, c)? };
    put(element, "__orbe_input_value", js(&value), c)?;
    put(element, "__orbe_value_dirty", false, c)?;
    let getter = NativeFunction::from_copy_closure(|this, _, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        val(&element, "__orbe_input_value", c)
    });
    let setter = NativeFunction::from_copy_closure(|this, args, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        let value = text(args.first().unwrap_or(&V::undefined()), c)?;
        put(&element, "__orbe_input_value", js(&forms::sanitize_input_value(&element, &value, c)?), c)?;
        put(&element, "__orbe_value_dirty", true, c)?;
        Ok(V::undefined())
    });
    element.define_property_or_throw(JsString::from("value"), PropertyDescriptor::builder()
        .get(native(c, "get value", getter, false)).set(native(c, "set value", setter, false))
        .enumerable(true).configurable(true).build(), c)?;
    Ok(())
}
fn install_checked_property(element: &Obj, checked: bool, c: &mut Ctx) -> JsResult<()> {
    put(element, "__orbe_checked", checked, c)?;
    put(element, "__orbe_checked_dirty", false, c)?;
    let getter = NativeFunction::from_copy_closure(|this, _, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        val(&element, "__orbe_checked", c)
    });
    let setter = NativeFunction::from_copy_closure(|this, args, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid element receiver"))?;
        let checked = args.first().is_some_and(V::to_boolean);
        put(&element, "__orbe_checked", checked, c)?;
        put(&element, "__orbe_checked_dirty", true, c)?;
        if checked { sync_radio_group(&element, c)?; }
        Ok(V::undefined())
    });
    let descriptor = PropertyDescriptor::builder()
        .get(native(c, "get checked", getter, false)).set(native(c, "set checked", setter, false))
        .enumerable(true).configurable(true).build();
    element.define_property_or_throw(JsString::from("checked"), descriptor, c)?;
    Ok(())
}
fn capture_option(value: Option<&V>, c: &mut Ctx) -> JsResult<bool> {
    match value {
        Some(value) if value.is_object() => Ok(val(&value.as_object().unwrap(), "capture", c)?.to_boolean()),
        Some(value) => Ok(value.to_boolean()),
        None => Ok(false),
    }
}
fn attach(o: &Obj, c: &mut Ctx) -> JsResult<()> {
    put(o, "__orbe_event_target", true, c)?;
    put(o, "__orbe_event_type_count", 0, c)?;
    let f = NativeFunction::from_copy_closure(|this, args, c| {
        let Some(target) = this.as_object() else {
            return Err(error("Invalid event target"));
        };
        if !val(&target, "__orbe_event_target", c)?.to_boolean() { return Err(error("Invalid event target")); }
        let Some(handler) = args.get(1).filter(|value| value.is_object()) else {
            return Ok(V::undefined());
        };
        let name = text(&args[0], c)?;
        if name.len() > 256 { return Err(error("Event type too long")); }
        let key = format!("__orbe_listener_{name}");
        let capture = capture_option(args.get(2), c)?;
        let options = args.get(2).and_then(V::as_object);
        let once = if let Some(options) = &options { val(options, "once", c)?.to_boolean() } else { false };
        let passive = if let Some(options) = &options { val(options, "passive", c)?.to_boolean() } else { false };
        let signal = if let Some(options) = options {
            let value = val(&options, "signal", c)?;
            if value.is_null_or_undefined() { None } else {
                let signal = value.as_object().ok_or_else(|| error("Invalid AbortSignal"))?;
                if !val(&signal, "__orbe_signal_brand", c)?.to_boolean() { return Err(error("Invalid AbortSignal")); }
                if val(&signal, "aborted", c)?.to_boolean() { return Ok(V::undefined()); }
                let records = val(&signal, "__orbe_abort_records", c)?.as_object()
                    .and_then(|object| JsArray::from_object(object).ok())
                    .ok_or_else(|| error("Invalid AbortSignal"))?;
                if records.length(c)? >= 4096 { return Err(error("Too many abort registrations")); }
                Some(records)
            }
        } else { None };
        if val(&target, &key, c)?.is_undefined() {
            let count = val(&target, "__orbe_event_type_count", c)?.to_u32(c)?;
            if count >= 128 { return Err(error("Too many event types")); }
            put(&target, "__orbe_event_type_count", count + 1, c)?;
        }
        let list = val(&target, &key, c)?
            .as_object()
            .and_then(|o| JsArray::from_object(o).ok())
            .map_or_else(|| JsArray::new(c), Ok)?;
        let mut active = Vec::new();
        for i in 0..list.length(c)? {
            if let Some(record) = list.get(i as u32, c)?.as_object() {
                if !val(&record, "removed", c)?.to_boolean() {
                    if !val(&record, "attribute", c)?.to_boolean()
                        && val(&record, "handler", c)?.strict_equals(handler)
                        && val(&record, "capture", c)?.to_boolean() == capture {
                        return Ok(V::undefined());
                    }
                    active.push(V::from(record));
                }
            }
        }
        if active.len() < 40 {
            let record = obj(c);
            put(&record, "handler", handler.clone(), c)?;
            put(&record, "once", once, c)?;
            put(&record, "passive", passive, c)?;
            put(&record, "capture", capture, c)?;
            put(&record, "removed", false, c)?;
            put(&record, "attribute", false, c)?;
            if let Some(signal) = signal { signal.push(record.clone(), c)?; }
            active.push(record.into());
            put(&target, &key, JsArray::from_iter(active, c), c)?
        }
        Ok(V::undefined())
    });
    put(
        o,
        "addEventListener",
        native(c, "addEventListener", f, false),
        c,
    )?;
    let remove = NativeFunction::from_copy_closure(|this, args, c| {
        let Some(target) = this.as_object() else {
            return Err(error("Invalid event target"));
        };
        if !val(&target, "__orbe_event_target", c)?.to_boolean() { return Err(error("Invalid event target")); }
        let Some(handler) = args.get(1).filter(|value| value.is_object()) else {
            return Ok(V::undefined());
        };
        let name = text(&args[0], c)?;
        let capture = capture_option(args.get(2), c)?;
        let key = format!("__orbe_listener_{name}");
        if let Some(list) = val(&target, &key, c)?.as_object() {
            let count = val(&list, "length", c)?.to_length(c)?.min(40) as u32;
            for i in 0..count {
                if let Some(record) = list.get(i, c)?.as_object() {
                    if !val(&record, "attribute", c)?.to_boolean()
                        && val(&record, "handler", c)?.strict_equals(handler)
                        && val(&record, "capture", c)?.to_boolean() == capture {
                        put(&record, "removed", true, c)?;
                    }
                }
            }
        }
        Ok(V::undefined())
    });
    put(
        o,
        "removeEventListener",
        native(c, "removeEventListener", remove, false),
        c,
    )?;
    for (kind, code) in [("click", 0_u8), ("input", 1), ("load", 2), ("DOMContentLoaded", 3), ("readystatechange", 4), ("submit", 5), ("change", 6), ("abort", 7), ("reset", 8)] {
        let event_name = |code| match code { 0 => "click", 1 => "input", 2 => "load", 3 => "DOMContentLoaded", 4 => "readystatechange", 5 => "submit", 6 => "change", 7 => "abort", _ => "reset" };
        let getter = NativeFunction::from_copy_closure_with_captures(move |this, _, code, c| {
            let target = this.as_object().ok_or_else(|| error("Invalid event target"))?;
            let key = format!("__orbe_listener_{}", event_name(*code));
            if let Some(list) = val(&target, &key, c)?.as_object() {
                let count = val(&list, "length", c)?.to_length(c)?.min(40) as u32;
                for i in 0..count {
                    if let Some(record) = list.get(i, c)?.as_object() {
                        if val(&record, "attribute", c)?.to_boolean() && !val(&record, "removed", c)?.to_boolean() {
                            return val(&record, "handler", c);
                        }
                    }
                }
            }
            Ok(V::null())
        }, code);
        let setter = NativeFunction::from_copy_closure_with_captures(move |this, args, code, c| {
            let target = this.as_object().ok_or_else(|| error("Invalid event target"))?;
            let key = format!("__orbe_listener_{}", event_name(*code));
            let list = val(&target, &key, c)?.as_object().and_then(|o| JsArray::from_object(o).ok())
                .map_or_else(|| JsArray::new(c), Ok)?;
            let handler = args.first().and_then(V::as_callable);
            let mut active = Vec::new();
            let mut existing = None;
            for i in 0..list.length(c)? {
                if let Some(record) = list.get(i as u32, c)?.as_object() {
                    if !val(&record, "removed", c)?.to_boolean() {
                        if val(&record, "attribute", c)?.to_boolean() { existing = Some(record.clone()); }
                        active.push(V::from(record));
                    }
                }
            }
            match (existing, handler) {
                (Some(record), Some(handler)) => put(&record, "handler", handler, c)?,
                (Some(record), None) => put(&record, "removed", true, c)?,
                (None, Some(handler)) if active.len() < 40 => {
                    let record = obj(c);
                    put(&record, "handler", handler, c)?;
                    put(&record, "capture", false, c)?;
                    put(&record, "once", false, c)?;
                    put(&record, "passive", false, c)?;
                    put(&record, "removed", false, c)?;
                    put(&record, "attribute", true, c)?;
                    active.push(record.into());
                    put(&target, &key, JsArray::from_iter(active, c), c)?;
                }
                _ => {}
            }
            Ok(V::undefined())
        }, code);
        let name = format!("on{kind}");
        let descriptor = PropertyDescriptor::builder()
            .get(native(c, &name, getter, false)).set(native(c, &name, setter, false))
            .enumerable(true).configurable(true).build();
        o.define_property_or_throw(JsString::from(name), descriptor, c)?;
    }
    Ok(())
}
fn make_event(kind: &str, target: &Obj, c: &mut Ctx) -> JsResult<Obj> {
    let e = obj(c);
    if let Some(prototype) = val(&c.global_object(), "__orbe_event_prototype", c)?.as_object() {
        e.set_prototype(Some(prototype));
    }
    put(&e, "__orbe_event_brand", true, c)?;
    put(&e, "__orbe_dispatching", true, c)?;
    put(&e, "__orbe_trusted", true, c)?;
    let trusted_getter = NativeFunction::from_copy_closure(|this, _, c| {
        let event = this.as_object().ok_or_else(|| error("Invalid event receiver"))?;
        val(&event, "__orbe_trusted", c)
    });
    e.define_property_or_throw(JsString::from("isTrusted"), PropertyDescriptor::builder()
        .get(native(c, "get isTrusted", trusted_getter, false)).enumerable(true).configurable(false).build(), c)?;
    put(&e, "type", js(kind), c)?;
    put(&e, "target", target.clone(), c)?;
    put(&e, "currentTarget", V::null(), c)?;
    put(&e, "eventPhase", 0, c)?;
    put(&e, "bubbles", matches!(kind, "click" | "input" | "change" | "submit" | "reset" | "DOMContentLoaded"), c)?;
    put(&e, "cancelable", matches!(kind, "click" | "submit" | "reset"), c)?;
    put(&e, "__orbe_default_prevented", false, c)?;
    let default_getter = NativeFunction::from_copy_closure(|this, _, c| {
        let event = this.as_object().ok_or_else(|| error("Invalid event receiver"))?;
        val(&event, "__orbe_default_prevented", c)
    });
    let descriptor = PropertyDescriptor::builder().get(native(c, "get defaultPrevented", default_getter, false))
        .enumerable(true).configurable(false).build();
    e.define_property_or_throw(JsString::from("defaultPrevented"), descriptor, c)?;
    put(&e, "__orbe_passive", false, c)?;
    put(&e, "__orbe_stopped", false, c)?;
    put(&e, "__orbe_immediate", false, c)?;
    for (name, immediate) in [("stopPropagation", false), ("stopImmediatePropagation", true)] {
        let f = NativeFunction::from_copy_closure_with_captures(|this, _, immediate, c| {
            if let Some(event) = this.as_object() {
                put(&event, "__orbe_stopped", true, c)?;
                if *immediate { put(&event, "__orbe_immediate", true, c)?; }
            }
            Ok(V::undefined())
        }, immediate);
        put(&e, name, native(c, name, f, false), c)?;
    }
    let prevent = NativeFunction::from_copy_closure(|this, _, c| {
        if let Some(event) = this.as_object() {
            if val(&event, "cancelable", c)?.to_boolean() && !val(&event, "__orbe_passive", c)?.to_boolean() {
                put(&event, "__orbe_default_prevented", true, c)?;
            }
        }
        Ok(V::undefined())
    });
    put(&e, "preventDefault", native(c, "preventDefault", prevent, false), c)?;
    Ok(e)
}
fn finish_event(event: &Obj, c: &mut Ctx) -> JsResult<()> {
    put(event, "currentTarget", V::null(), c)?;
    put(event, "eventPhase", 0, c)?;
    put(event, "__orbe_dispatching", false, c)?;
    put(event, "__orbe_stopped", false, c)?;
    put(event, "__orbe_immediate", false, c)?;
    Ok(())
}
fn dispatch(o: &Obj, kind: &str, e: &Obj, capture: bool, phase: i32, c: &mut Ctx) -> JsResult<usize> {
    put(&e, "currentTarget", o.clone(), c)?;
    put(&e, "eventPhase", phase, c)?;
    let mut records = vec![];
    if let Some(list) = val(o, &format!("__orbe_listener_{kind}"), c)?.as_object() {
        let count = val(&list, "length", c)?.to_length(c)?.min(40) as u32;
        for n in 0..count {
            if let Some(record) = list.get(n, c)?.as_object() {
                records.push(record)
            }
        }
    }
    let mut errors = 0;
    for record in records {
        if val(e, "__orbe_immediate", c)?.to_boolean() { break; }
        if val(&record, "removed", c)?.to_boolean() {
            continue;
        }
        if val(&record, "capture", c)?.to_boolean() != capture { continue; }
        if val(&record, "once", c)?.to_boolean() {
            put(&record, "removed", true, c)?;
        }
        put(e, "__orbe_passive", val(&record, "passive", c)?.to_boolean(), c)?;
        let handler = val(&record, "handler", c)?;
        if let Some(f) = handler.as_callable() {
            match f.call(&o.clone().into(), &[e.clone().into()], c) {
                Ok(value) if value.as_boolean() == Some(false) && val(&record, "attribute", c)?.to_boolean()
                    && val(e, "cancelable", c)?.to_boolean() => { put(e, "__orbe_default_prevented", true, c)?; }
                Ok(_) => {}
                Err(_) => errors += 1,
            }
        } else if let Some(listener) = handler.as_object() {
            match val(&listener, "handleEvent", c) {
                Ok(method) => {
                    if let Some(f) = method.as_callable() {
                        if f.call(&handler, &[e.clone().into()], c).is_err() { errors += 1; }
                    } else {
                        errors += 1;
                    }
                }
                Err(_) => errors += 1,
            }
        }
        put(e, "__orbe_passive", false, c)?;
    }
    Ok(errors)
}
fn change_ready_state(doc: &Obj, global: &Obj, state: &str, c: &mut Ctx) -> JsResult<usize> {
    put(doc, "readyState", js(state), c)?;
    let event = make_event("readystatechange", doc, c)?;
    let mut errors = dispatch(global, "readystatechange", &event, true, 1, c).unwrap_or(1);
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        errors += dispatch(doc, "readystatechange", &event, true, 2, c).unwrap_or(1);
        if !val(&event, "__orbe_immediate", c)?.to_boolean() {
            errors += dispatch(doc, "readystatechange", &event, false, 2, c).unwrap_or(1);
        }
    }
    finish_event(&event, c)?;
    Ok(errors)
}
struct SimpleSelector<'a> {
    tag: Option<&'a str>,
    ids: Vec<&'a str>,
    classes: Vec<&'a str>,
    attributes: Vec<AttributeSelector<'a>>,
}
struct AttributeSelector<'a> { name: &'a str, value: Option<&'a str>, operator: u8, insensitive: bool }
fn selector_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') || !byte.is_ascii()
}
fn parse_simple_selector(input: &str) -> Option<SimpleSelector<'_>> {
    let input = input.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'));
    let bytes = input.as_bytes();
    if bytes.is_empty() { return None; }
    let mut pos = 0;
    let mut result = SimpleSelector { tag: None, ids: vec![], classes: vec![], attributes: vec![] };
    if bytes[0] == b'*' {
        pos = 1;
    } else if !matches!(bytes[0], b'#' | b'.' | b'[') {
        while pos < bytes.len() && selector_name_byte(bytes[pos]) { pos += 1; }
        if pos == 0 { return None; }
        result.tag = Some(&input[..pos]);
    }
    while pos < bytes.len() {
        let kind = bytes[pos];
        if kind == b'[' {
            let start = pos + 1;
            let mut quote = None;
            pos += 1;
            while pos < bytes.len() {
                let b = bytes[pos];
                if b == b'\\' { return None; }
                if let Some(q) = quote { if b == q { quote = None; } }
                else if matches!(b, b'\'' | b'"') { quote = Some(b); }
                else if b == b']' { break; }
                else if b == b'[' { return None; }
                pos += 1;
            }
            if pos == bytes.len() || quote.is_some() { return None; }
            result.attributes.push(parse_attribute_selector(&input[start..pos])?);
            pos += 1;
            continue;
        }
        if kind != b'#' && kind != b'.' { return None; }
        pos += 1;
        let start = pos;
        while pos < bytes.len() && selector_name_byte(bytes[pos]) { pos += 1; }
        if start == pos { return None; }
        if kind == b'#' { result.ids.push(&input[start..pos]); }
        else { result.classes.push(&input[start..pos]); }
    }
    Some(result)
}
fn html_space(c: char) -> bool { matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') }
fn parse_attribute_selector(input: &str) -> Option<AttributeSelector<'_>> {
    let bytes = input.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    let start = pos;
    while pos < bytes.len() && selector_name_byte(bytes[pos]) { pos += 1; }
    if pos == start { return None; }
    let name = &input[start..pos];
    while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    if pos == bytes.len() { return Some(AttributeSelector { name, value: None, operator: 0, insensitive: false }); }
    let operator = match bytes[pos] {
        b'=' => { pos += 1; 0 },
        b'~' | b'|' | b'^' | b'$' | b'*' if bytes.get(pos + 1) == Some(&b'=') => {
            let op = match bytes[pos] { b'~' => 1, b'|' => 2, b'^' => 3, b'$' => 4, _ => 5 };
            pos += 2; op
        }
        _ => return None,
    };
    while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    if pos == bytes.len() { return None; }
    let value;
    if matches!(bytes[pos], b'\'' | b'"') {
        let quote = bytes[pos]; pos += 1;
        let start = pos;
        while pos < bytes.len() && bytes[pos] != quote { pos += 1; }
        if pos == bytes.len() { return None; }
        value = &input[start..pos]; pos += 1;
    } else {
        let start = pos;
        while pos < bytes.len() && selector_name_byte(bytes[pos]) { pos += 1; }
        if pos == start { return None; }
        value = &input[start..pos];
    }
    let before_space = pos;
    while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    let mut insensitive = false;
    if pos < bytes.len() {
        if pos == before_space || !matches!(bytes[pos], b'i' | b'I' | b's' | b'S') { return None; }
        insensitive = matches!(bytes[pos], b'i' | b'I'); pos += 1;
        while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    }
    if pos != bytes.len() { return None; }
    Some(AttributeSelector { name, value: Some(value), operator, insensitive })
}
struct ComplexSelector<'a> {
    parts: Vec<SimpleSelector<'a>>,
    relations: Vec<u8>,
}
fn parse_complex_selector(input: &str) -> Option<ComplexSelector<'_>> {
    let bytes = input.as_bytes();
    let mut pos = 0;
    let mut parts = Vec::new();
    let mut relations = Vec::new();
    while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
    loop {
        let start = pos;
        let mut bracket = false;
        let mut quote = None;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'\\' { return None; }
            if let Some(q) = quote {
                if b == q { quote = None; }
            } else if bracket && matches!(b, b'\'' | b'"') {
                quote = Some(b);
            } else if b == b'[' {
                if bracket { return None; }
                bracket = true;
            } else if b == b']' {
                if !bracket { return None; }
                bracket = false;
            } else if !bracket && (html_space(b as char) || matches!(b, b'>' | b'+' | b'~')) {
                break;
            }
            pos += 1;
        }
        if bracket || quote.is_some() { return None; }
        if start == pos || parts.len() >= 32 { return None; }
        parts.push(parse_simple_selector(&input[start..pos])?);
        let before_space = pos;
        while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
        if pos == bytes.len() { break; }
        let relation = match bytes[pos] { b'>' => 1, b'+' => 2, b'~' => 3, _ => 0 };
        if relation != 0 {
            pos += 1;
            while pos < bytes.len() && html_space(bytes[pos] as char) { pos += 1; }
        } else if before_space == pos {
            return None;
        }
        if pos == bytes.len() { return None; }
        relations.push(relation);
    }
    Some(ComplexSelector { parts, relations })
}
fn parse_selector_list(input: &str) -> Option<Vec<ComplexSelector<'_>>> {
    let bytes = input.as_bytes();
    let mut start = 0;
    let mut bracket = false;
    let mut quote = None;
    let mut result = Vec::new();
    for (index, &b) in bytes.iter().enumerate() {
        if b == b'\\' { return None; }
        if let Some(q) = quote {
            if b == q { quote = None; }
        } else if bracket && matches!(b, b'\'' | b'"') {
            quote = Some(b);
        } else if b == b'[' {
            if bracket { return None; }
            bracket = true;
        } else if b == b']' {
            if !bracket { return None; }
            bracket = false;
        } else if b == b',' && !bracket {
            result.push(parse_complex_selector(&input[start..index])?);
            start = index + 1;
        }
    }
    if bracket || quote.is_some() { return None; }
    result.push(parse_complex_selector(&input[start..])?);
    Some(result)
}
fn matches_simple(el: &Obj, selector: &SimpleSelector<'_>, c: &mut Ctx) -> JsResult<bool> {
    let tag = prop(el, "tagName", c)?;
    let id = prop(el, "id", c)?;
    let classes = prop(el, "className", c)?;
    if !(selector.tag.is_none_or(|t| tag.eq_ignore_ascii_case(t))
        && selector.ids.iter().all(|name| *name == id)
        && selector.classes.iter().all(|name| classes.split(html_space).any(|class| class == *name))) {
        return Ok(false);
    }
    for attribute in &selector.attributes {
        let Some(actual) = read_attribute(el, attribute.name, c)? else { return Ok(false); };
        if let Some(expected) = attribute.value {
            let (actual, expected) = if attribute.insensitive {
                (actual.to_ascii_lowercase(), expected.to_ascii_lowercase())
            } else { (actual, expected.to_owned()) };
            let matches = match attribute.operator {
                0 => actual == expected,
                1 => !expected.is_empty() && !expected.chars().any(html_space)
                    && actual.split(html_space).any(|part| part == expected),
                2 => actual == expected || actual.strip_prefix(&expected).is_some_and(|suffix| suffix.starts_with('-')),
                3 => !expected.is_empty() && actual.starts_with(&expected),
                4 => !expected.is_empty() && actual.ends_with(&expected),
                5 => !expected.is_empty() && actual.contains(&expected),
                _ => false,
            };
            if !matches { return Ok(false); }
        }
    }
    Ok(true)
}
fn matches_complex(index: usize, selector: &ComplexSelector<'_>, items: &[Obj], parents: &[Option<usize>], previous: &[Option<usize>], adjacent: &[bool], c: &mut Ctx) -> JsResult<bool> {
    if !matches_simple(&items[index], selector.parts.last().unwrap(), c)? { return Ok(false); }
    let mut candidates = vec![index];
    for position in (0..selector.relations.len()).rev() {
        let mut next = Vec::new();
        let mut seen = vec![false; items.len()];
        for current in candidates {
            let relation = selector.relations[position];
            let mut candidate = match relation {
                0 | 1 => parents[current],
                2 if adjacent[current] => previous[current],
                2 => None,
                _ => previous[current],
            };
            while let Some(i) = candidate {
                if seen[i] { break; }
                seen[i] = true;
                if matches_simple(&items[i], &selector.parts[position], c)? { next.push(i); }
                if relation == 1 || relation == 2 { break; }
                candidate = if relation == 0 { parents[i] } else { previous[i] };
            }
        }
        if next.is_empty() { return Ok(false); }
        candidates = next;
    }
    Ok(true)
}
type SelectorTree = (Vec<Obj>, Vec<Option<usize>>, Vec<Option<usize>>, Vec<bool>);
fn element_selector_methods(els: &[Obj], parents: &[Option<usize>], previous: &[Option<usize>], adjacent: &[bool], c: &mut Ctx) -> JsResult<()> {
    for (name, closest) in [("matches", false), ("closest", true)] {
        let f = NativeFunction::from_copy_closure_with_captures(
            move |this, args, captures: &SelectorTree, c| {
                let (items, parents, previous, adjacent) = captures;
                let Some(index) = items.iter().position(|el| this.strict_equals(&V::from(el.clone()))) else {
                    return Err(error("Invalid element receiver"));
                };
                let query = text(args.first().unwrap_or(&V::undefined()), c)?;
                let parsed = parse_selector_list(&query);
                let mut candidate = Some(index);
                while let Some(index) = candidate {
                    if let Some(selectors) = &parsed {
                        for selector in selectors {
                            if matches_complex(index, selector, items, parents, previous, adjacent, c)? {
                                return Ok(if closest { items[index].clone().into() } else { true.into() });
                            }
                        }
                    }
                    if !closest { break; }
                    candidate = parents[index];
                }
                Ok(if closest { V::null() } else { false.into() })
            },
            (els.to_vec(), parents.to_vec(), previous.to_vec(), adjacent.to_vec()),
        );
        let method = native(c, name, f, false);
        for el in els { put(el, name, method.clone(), c)?; }
    }
    Ok(())
}
fn selectors(doc: &Obj, els: &[Obj], parents: &[Option<usize>], previous: &[Option<usize>], adjacent: &[bool], c: &mut Ctx) -> JsResult<()> {
    let factory = c.eval(Source::from_bytes(include_str!("live_collection.js")))?.as_object()
        .ok_or_else(|| error("Collection factory unavailable"))?;
    for (name, mode) in [
        ("getElementById", 0),
        ("querySelector", 1),
        ("querySelectorAll", 2),
        ("getElementsByTagName", 3),
        ("getElementsByClassName", 4),
        ("getElementsByName", 5),
    ] {
        let f = NativeFunction::from_copy_closure_with_captures(
            move |this, args, captures: &(SelectorTree, Obj, Obj), c| {
                let ((items, parents, previous, adjacent), document, factory) = captures;
                let scope = if this.strict_equals(&V::from(document.clone())) {
                    None
                } else {
                    if mode == 0 || mode == 5 { return Err(error("Invalid document receiver")); }
                    Some(items.iter().position(|el| this.strict_equals(&V::from(el.clone())))
                        .ok_or_else(|| error("Invalid element receiver"))?)
                };
                let q = text(args.first().unwrap_or(&V::undefined()), c)?;
                if mode >= 3 {
                    let find = NativeFunction::from_copy_closure_with_captures(
                        move |_, _, captures: &(Vec<Obj>, Vec<Option<usize>>, String, Option<usize>), c| {
                            let (items, parents, query, scope) = captures;
                            let requested: Vec<_> = query.split(html_space).filter(|s| !s.is_empty()).collect();
                            let mut hits = Vec::new();
                            for (index, el) in items.iter().enumerate() {
                                if let Some(scope) = scope {
                                    let mut ancestor = parents[index];
                                    let mut in_scope = false;
                                    while let Some(parent) = ancestor {
                                        if parent == *scope { in_scope = true; break; }
                                        ancestor = parents[parent];
                                    }
                                    if !in_scope { continue; }
                                }
                                let found = match mode {
                                    3 => query == "*" || prop(el, "tagName", c)?.eq_ignore_ascii_case(query),
                                    4 => {
                                        let classes = prop(el, "className", c)?;
                                        !requested.is_empty() && requested.iter().all(|name| classes.split(html_space).any(|class| class == *name))
                                    }
                                    _ => read_attribute(el, "name", c)?.is_some_and(|name| name == *query),
                                };
                                if found { hits.push(V::from(el.clone())); }
                            }
                            Ok(JsArray::from_iter(hits, c).into())
                        },
                        (items.clone(), parents.clone(), q.clone(), scope),
                    );
                    return factory.call(&V::undefined(), &[native(c, "find", find, false), (mode != 5).into()], c);
                }
                let parsed = if mode == 1 || mode == 2 {
                    parse_selector_list(&q)
                } else { None };
                let mut hits = vec![];
                for (index, el) in items.iter().enumerate() {
                    if let Some(scope) = scope {
                        let mut ancestor = parents[index];
                        let mut in_scope = false;
                        while let Some(parent) = ancestor {
                            if parent == scope { in_scope = true; break; }
                            ancestor = parents[parent];
                        }
                        if !in_scope { continue; }
                    }
                    let found = if mode == 0 {
                        prop(el, "id", c)? == q && !q.is_empty()
                    } else {
                        let mut matched = false;
                        if let Some(selectors) = &parsed {
                            for selector in selectors {
                                if matches_complex(index, selector, items, parents, previous, adjacent, c)? { matched = true; break; }
                            }
                        }
                        matched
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
                    let collection = JsArray::from_iter(hits, c);
                    let item = NativeFunction::from_copy_closure(|this, args, c| {
                        let collection = this.as_object().ok_or_else(|| error("Invalid collection receiver"))?;
                        let index = args.first().ok_or_else(|| error("Missing index"))?.to_u32(c)?;
                        let value = collection.get(index, c)?;
                        Ok(if value.is_undefined() { V::null() } else { value })
                    });
                    collection.define_property_or_throw(JsString::from("item"), PropertyDescriptor::builder()
                        .value(native(c, "item", item, false)).writable(true).configurable(true).build(), c)?;
                    Ok(collection.into())
                }
            },
            ((els.to_vec(), parents.to_vec(), previous.to_vec(), adjacent.to_vec()), doc.clone(), factory.clone()),
        );
        let method = native(c, name, f, false);
        put(doc, name, method.clone(), c)?;
        if mode != 0 && mode != 5 {
            for el in els { put(el, name, method.clone(), c)?; }
        }
    }
    Ok(())
}
struct Dom {
    c: Ctx,
    doc: Obj,
    timers: Obj,
    els: Vec<Obj>,
    previous: Vec<Element>,
    styles: Vec<(String, String)>,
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
        if let Ok(parsed) = url::Url::parse(&page.url) {
            let hostname = parsed.host_str().unwrap_or("");
            let port = parsed.port().map(|port| port.to_string()).unwrap_or_default();
            let host = if port.is_empty() { hostname.to_owned() } else { format!("{hostname}:{port}") };
            let search = parsed.query().filter(|s| !s.is_empty()).map(|s| format!("?{s}")).unwrap_or_default();
            let hash = parsed.fragment().filter(|s| !s.is_empty()).map(|s| format!("#{s}")).unwrap_or_default();
            for (key, value) in [
                ("protocol", format!("{}:", parsed.scheme())),
                ("hostname", hostname.to_owned()),
                ("port", port),
                ("host", host),
                ("pathname", parsed.path().to_owned()),
                ("search", search),
                ("hash", hash),
                ("origin", parsed.origin().ascii_serialization()),
            ] {
                put(&location, key, js(&value), c)?;
            }
        }
        let to_string = NativeFunction::from_copy_closure(|this, _, c| {
            match this.as_object() {
                Some(location) => val(&location, "href", c),
                None => Err(error("Invalid location receiver")),
            }
        });
        put(&location, "toString", native(c, "toString", to_string, false), c)?;
        put(&global, "location", location.clone(), c)?;
        put(&doc, "location", location, c)?;
        put(&doc, "URL", js(&page.url), c)?;
        put(&doc, "title", js(&page.title), c)?;
        put(&doc, "readyState", js("loading"), c)?;
        attach(&doc, c)?;
        attach(&global, c)?;
        wasm::install(c, &global)?;
        text_encoding::install(c, &global)?;
        let search_params_api = search_params::install(c, &global)?;
        web_url::install(c, &global, search_params_api)?;
        let timers = timers::install(c, &global)?;
        microtasks::install(c, &global)?;
        let dataset_factory = c.eval(Source::from_bytes(include_str!("dataset.js")))?;
        let token_list_factory = c.eval(Source::from_bytes(include_str!("token_list.js")))?;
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
            install_attributes(&e, &data.attributes, c)?;
            if data.tag == "input" {
                let checked = data.checked.unwrap_or(read_attribute(&e, "checked", c)?.is_some());
                install_checked_property(&e, checked, c)?;
            }
            if data.tag == "input" { install_input_value(&e, &data.value, c)?; }
            install_form_booleans(&e, &data.tag, c)?;
            install_reflected_strings(&e, &data.tag, c)?;
            let dataset = dataset_factory.as_callable().ok_or_else(|| error("Dataset factory unavailable"))?
                .call(&V::undefined(), &[e.clone().into()], c)?;
            e.define_property_or_throw(JsString::from("dataset"), PropertyDescriptor::builder()
                .value(dataset).writable(false).enumerable(true).configurable(true).build(), c)?;
            let style = obj(c);
            for k in ["backgroundColor", "color"] {
                put(&style, k, js(""), c)?
            }
            put(&e, "style", style, c)?;
            attach(&e, c)?;
            token_list::install(&e, &token_list_factory, c)?;
            if data.tag == "body" {
                put(&doc, "body", e.clone(), c)?
            }
            if data.tag == "html" {
                put(&doc, "documentElement", e.clone(), c)?
            }
            els.push(e);
        }
        let parents: Vec<_> = page.elements.iter().enumerate()
            .map(|(index, element)| element.parent.filter(|parent| *parent < index))
            .collect();
        let previous: Vec<_> = page.elements.iter().enumerate()
            .map(|(index, element)| element.previous.filter(|previous| *previous < index))
            .collect();
        let adjacent: Vec<_> = page.elements.iter().enumerate()
            .map(|(index, element)| element.adjacent && previous[index].is_some())
            .collect();
        for (index, element) in els.iter().enumerate() {
            let parent = parents[index].and_then(|parent| els.get(parent));
            let parent_element = parent.map_or_else(V::null, |parent| parent.clone().into());
            let parent_node = parent.map_or_else(
                || if page.elements[index].tag.eq_ignore_ascii_case("html") { doc.clone().into() } else { V::null() },
                |parent| parent.clone().into(),
            );
            put(element, "parentElement", parent_element, c)?;
            put(element, "parentNode", parent_node, c)?;
        }
        selectors(&doc, &els, &parents, &previous, &adjacent, c)?;
        element_selector_methods(&els, &parents, &previous, &adjacent, c)?;
        let tags: Vec<_> = page.elements.iter().map(|element| element.tag.to_ascii_lowercase()).collect();
        forms::install(&doc, &els, &page.elements, &parents, &tags, c)?;
        events::install(&doc, &els, &parents, c)?;
        let mut errors = 0;
        for script in page.scripts {
            if c.eval(Source::from_bytes(&script)).is_err() {
                errors += 1
            }
            if c.run_jobs().is_err() {
                errors += 1
            }
        }
        errors += change_ready_state(&doc, &global, "interactive", c)?;
        if c.run_jobs().is_err() { errors += 1; }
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
        let ready = make_event("DOMContentLoaded", &doc, c)?;
        errors += dispatch(&global, "DOMContentLoaded", &ready, true, 1, c).unwrap_or(1);
        if !val(&ready, "__orbe_stopped", c)?.to_boolean() {
            errors += dispatch(&doc, "DOMContentLoaded", &ready, true, 2, c).unwrap_or(1);
            if !val(&ready, "__orbe_immediate", c)?.to_boolean() {
                errors += dispatch(&doc, "DOMContentLoaded", &ready, false, 2, c).unwrap_or(1);
            }
        }
        if !val(&ready, "__orbe_stopped", c)?.to_boolean() {
            errors += dispatch(&global, "DOMContentLoaded", &ready, false, 3, c).unwrap_or(1);
        }
        finish_event(&ready, c)?;
        if c.run_jobs().is_err() { errors += 1; }
        errors += change_ready_state(&doc, &global, "complete", c)?;
        if c.run_jobs().is_err() { errors += 1; }
        let load = make_event("load", &global, c)?;
        errors += dispatch(&global, "load", &load, true, 2, c).unwrap_or(1);
        if !val(&load, "__orbe_immediate", c)?.to_boolean() {
            errors += dispatch(&global, "load", &load, false, 2, c).unwrap_or(1);
        }
        finish_event(&load, c)?;
        if c.run_jobs().is_err() {
            errors += 1
        }
        let mut dom = Dom {
            styles: vec![Default::default(); els.len()],
            c: context,
            doc,
            timers,
            els,
            previous: page.elements,
            title: page.title,
        };
        let first = dom.changes(errors)?;
        Ok((dom, first))
    }
    fn event(&mut self, kind: &str, path: Vec<usize>) -> JsResult<Reply> {
        self.event_with_submitter(kind, path, None)
    }
    fn event_with_submitter(&mut self, kind: &str, path: Vec<usize>, submitter: Option<usize>) -> JsResult<Reply> {
        let mut errors = 0;
        let mut default_prevented = false;
        if let Some(target) = path.first().and_then(|&id| self.els.get(id)) {
            if kind == "submit" {
                let form_index = path[0];
                let no_validate = val(target, "noValidate", &mut self.c)?.to_boolean()
                    || submitter.and_then(|index| self.els.get(index))
                        .is_some_and(|button| val(button, "formNoValidate", &mut self.c).is_ok_and(|value| value.to_boolean()));
                if self.previous.get(form_index).is_some_and(|element| element.tag.eq_ignore_ascii_case("form"))
                    && !no_validate {
                    let check = val(target, "checkValidity", &mut self.c)?;
                    if let Some(check) = check.as_callable() {
                        if !check.call(&target.clone().into(), &[], &mut self.c)?.to_boolean() {
                            let mut reply = self.changes(0)?;
                            reply.default_prevented = true;
                            return Ok(reply);
                        }
                    }
                }
            }
            let event = make_event(kind, target, &mut self.c)?;
            if kind == "submit" {
                let submitter = submitter.and_then(|index| self.els.get(index))
                    .map_or_else(V::null, |element| element.clone().into());
                put(&event, "submitter", submitter, &mut self.c)?;
            }
            let global = self.c.global_object();
            let mut ancestors = vec![global, self.doc.clone()];
            for i in path.iter().take(32).skip(1).rev() {
                if let Some(el) = self.els.get(*i) { ancestors.push(el.clone()); }
            }
            for el in &ancestors {
                errors += dispatch(el, kind, &event, true, 1, &mut self.c).unwrap_or(1);
                if val(&event, "__orbe_stopped", &mut self.c)?.to_boolean() { break; }
            }
            if !val(&event, "__orbe_stopped", &mut self.c)?.to_boolean() {
                errors += dispatch(target, kind, &event, true, 2, &mut self.c).unwrap_or(1);
                if !val(&event, "__orbe_immediate", &mut self.c)?.to_boolean() {
                    errors += dispatch(target, kind, &event, false, 2, &mut self.c).unwrap_or(1);
                }
            }
            if !val(&event, "__orbe_stopped", &mut self.c)?.to_boolean() {
                for el in ancestors.iter().rev() {
                    errors += dispatch(el, kind, &event, false, 3, &mut self.c).unwrap_or(1);
                    if val(&event, "__orbe_stopped", &mut self.c)?.to_boolean() { break; }
                }
            }
            finish_event(&event, &mut self.c)?;
            default_prevented = val(&event, "__orbe_default_prevented", &mut self.c)?.to_boolean();
            if self.c.run_jobs().is_err() {
                errors += 1
            }
        }
        let mut reply = self.changes(errors)?;
        reply.default_prevented = default_prevented;
        Ok(reply)
    }
    fn click(&mut self, path: Vec<usize>) -> JsResult<Reply> {
        self.event("click", path)
    }
    fn click_with_values(&mut self, path: Vec<usize>, values: Vec<(usize, String)>, checks: Vec<(usize, bool)>) -> JsResult<Reply> {
        let changed_target = path.first().is_some_and(|target| checks.iter().any(|(index, _)| index == target));
        let restore_radio = if changed_target {
            if let Some(&index) = path.first() {
                let group = forms::radio_group(&self.els, &self.previous, index, &mut self.c)?;
                let mut states = Vec::new();
                for &member in &group {
                    let checked = val(&self.els[member], "__orbe_checked", &mut self.c)?;
                    if !checked.is_undefined() { states.push((member, checked.to_boolean())); }
                }
                (!group.is_empty()).then_some((index, group, states))
            } else { None }
        } else { None };
        let restore_checkbox = if changed_target {
            if let Some(&index) = path.first() {
                if let Some(element) = self.els.get(index) {
                    let is_checkbox = self.previous[index].tag == "input"
                        && read_attribute(element, "type", &mut self.c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("checkbox"));
                    if is_checkbox { Some((index, val(element, "checked", &mut self.c)?.to_boolean())) } else { None }
                } else { None }
            } else { None }
        } else { None };
        let mut reply = self.event_with_values("click", path.clone(), values, checks, None)?;
        if reply.default_prevented {
            if let Some((index, checked)) = restore_checkbox {
                put(&self.els[index], "checked", checked, &mut self.c)?;
                let restored = self.changes(0)?;
                reply.patches.extend(restored.patches);
            } else if let Some((index, group, states)) = restore_radio {
                if forms::radio_group(&self.els, &self.previous, index, &mut self.c)? == group {
                    for (member, checked) in states {
                        put(&self.els[member], "__orbe_checked", checked, &mut self.c)?;
                    }
                    let restored = self.changes(0)?;
                    reply.patches.extend(restored.patches);
                }
            }
        }
        if !reply.default_prevented {
            if let Some(&index) = path.first() {
                if let Some(target) = self.els.get(index) {
                    let tag = self.previous.get(index).map(|element| element.tag.to_ascii_lowercase()).unwrap_or_default();
                    let kind = if tag == "input" { forms::input_type(target, &mut self.c)? }
                        else if tag == "button" { read_attribute(target, "type", &mut self.c)?.unwrap_or_else(|| "submit".into()).to_ascii_lowercase() }
                        else { String::new() };
                    if matches!(tag.as_str(), "input" | "button") && kind == "reset" {
                        if let Some(form) = val(target, "form", &mut self.c)?.as_object() {
                            if let Some(reset) = val(&form, "reset", &mut self.c)?.as_callable() {
                                reset.call(&V::from(form.clone()), &[], &mut self.c)?;
                                let reset_changes = self.changes(0)?;
                                if reset_changes.title.is_some() { reply.title = reset_changes.title; }
                                reply.errors += reset_changes.errors;
                                reply.patches.extend(reset_changes.patches);
                            }
                        }
                    }
                }
            }
        }
        if changed_target && !reply.default_prevented {
            for kind in ["input", "change"] {
                let next = self.event(kind, path.clone())?;
                if next.title.is_some() { reply.title = next.title; }
                reply.errors += next.errors;
                reply.patches.extend(next.patches);
                reply.timer_delay_ms = next.timer_delay_ms;
            }
        }
        Ok(reply)
    }
    fn event_with_values(&mut self, kind: &str, path: Vec<usize>, values: Vec<(usize, String)>, checks: Vec<(usize, bool)>, submitter: Option<usize>) -> JsResult<Reply> {
        if kind == "input" {
            for (index, _) in &values {
                if let Some(element) = self.els.get(*index) {
                    put(element, "__orbe_user_edited", true, &mut self.c)?;
                }
            }
        }
        self.sync_values(values, checks)?;
        self.event_with_submitter(kind, path, submitter)
    }
    fn sync_values(&mut self, values: Vec<(usize, String)>, checks: Vec<(usize, bool)>) -> JsResult<()> {
        for (index, value) in values {
            if let Some(element) = self.els.get(index) {
                put(element, "value", js(&value), &mut self.c)?;
                self.previous[index].value = value;
            }
        }
        for (index, checked) in checks {
            if let Some(element) = self.els.get(index) {
                put(element, "checked", checked, &mut self.c)?;
                self.previous[index].checked = Some(checked);
            }
        }
        Ok(())
    }
    fn timer_tick(&mut self, values: Vec<(usize, String)>, checks: Vec<(usize, bool)>) -> JsResult<Reply> {
        self.sync_values(values, checks)?;
        let mut errors = usize::from(timers::run_one(&self.timers, &mut self.c).is_err());
        if self.c.run_jobs().is_err() { errors += 1; }
        self.changes(errors)
    }
    fn changes(&mut self, errors: usize) -> JsResult<Reply> {
        let c = &mut self.c;
        let mut reply = Reply {
            errors: errors.saturating_add(microtasks::take_errors(c)?),
            timer_delay_ms: timers::next_delay(&self.timers, c)?,
            ..Default::default()
        };
        if let Some(submission) = val(&self.doc, "__orbe_pending_submission", c)?.as_object()
            .and_then(|object| JsArray::from_object(object).ok()) {
            if submission.length(c)? >= 3 {
                let form = submission.get(0, c)?.to_u32(c)? as usize;
                let submitter = submission.get(1, c)?;
                let canceled = submission.get(2, c)?.to_boolean();
                reply.submission = Some(Submission {
                    form,
                    submitter: if submitter.is_null() || submitter.is_undefined() { None } else { Some(submitter.to_u32(c)? as usize) },
                    canceled,
                });
            }
            put(&self.doc, "__orbe_pending_submission", V::undefined(), c)?;
        }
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
            let id = prop(el, "id", c)?;
            if id != before.id {
                before.id = id.clone();
                patch.id = Some(id);
            }
            if matches!(before.tag.as_str(), "input" | "textarea") {
                let value = prop(el, "value", c)?;
                if value != before.value {
                    if value.len() > 65536 {
                        return Err(error("Valor grande demais"));
                    }
                    before.value = value.clone();
                    patch.value = Some(value);
                }
            }
            if let Some(previous_checked) = &mut before.checked {
                let checked = val(el, "checked", c)?.to_boolean();
                if checked != *previous_checked {
                    *previous_checked = checked;
                    patch.checked = Some(checked);
                }
            }
            let class = prop(el, "className", c)?;
            if class != before.class {
                before.class = class.clone();
                patch.class = Some(class)
            }
            if let Some(changes) = val(el, "__orbe_attribute_changes", c)?.as_object() {
                let count = val(&changes, "length", c)?.to_length(c)?.min(128) as u32;
                let mut names = HashSet::new();
                for index in 0..count {
                    let name = text(&changes.get(index, c)?, c)?;
                    if names.insert(name.clone()) {
                        patch.attributes.push((name.clone(), read_attribute(el, &name, c)?));
                    }
                }
                if count > 0 { put(el, "__orbe_attribute_changes", JsArray::new(c)?, c)?; }
            }
            let (fg, bg) = &mut self.styles[index];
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
                || patch.id.is_some()
                || patch.value.is_some()
                || patch.checked.is_some()
                || !patch.attributes.is_empty()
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
            Input::ClickWithValues { path, values, checks, sequence } => {
                if let Some(dom) = state.as_mut() {
                    dom.click_with_values(path, values, checks).map(|mut reply| { reply.sequence = sequence; reply })
                } else {
                    break;
                }
            }
            Input::InputWithValues { path, values, checks, sequence } => {
                if let Some(dom) = state.as_mut() {
                    dom.event_with_values("input", path, values, checks, None).map(|mut reply| { reply.sequence = sequence; reply })
                } else {
                    break;
                }
            }
            Input::ChangeWithValues { path, values, checks, sequence } => {
                if let Some(dom) = state.as_mut() {
                    dom.event_with_values("change", path, values, checks, None).map(|mut reply| { reply.sequence = sequence; reply })
                } else { break; }
            }
            Input::TimerTick { values, checks, sequence } => {
                if let Some(dom) = state.as_mut() {
                    dom.timer_tick(values, checks).map(|mut reply| { reply.sequence = sequence; reply })
                } else { break; }
            }
            Input::SubmitWithValues { path, values, checks, sequence, submitter } => {
                if let Some(dom) = state.as_mut() {
                    dom.event_with_values("submit", path, values, checks, submitter).map(|mut reply| { reply.sequence = sequence; reply })
                } else { break; }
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
    fn class_list_exposes_live_tokens_and_raw_value() {
        let (_, reply) = run(r#"
            const b = document.getElementById('btn'), list = b.classList;
            b.className = 'one  one\ttwo';
            if (list !== b.classList || list.value !== 'one  one\ttwo' || String(list) !== list.value ||
                list.length !== 2 || list[0] !== 'one' || list[1] !== 'two' || list[2] !== undefined || !(1 in list)) throw Error('initial');
            let seen = [];
            list.forEach((value, index, owner) => { if (owner !== list) throw Error('owner'); seen.push(index + ':' + value); if (index === 0) list.add('three'); });
            if (seen.join(',') !== '0:one,1:two,2:three' || [...list].join('|') !== 'one|two|three' ||
                [...list.keys()].join(',') !== '0,1,2' || [...list.entries()][1].join(':') !== '1:two') throw Error('iteration');
            list.value = 'alpha  beta';
            if (b.getAttribute('class') !== 'alpha  beta' || list.length !== 2 || list.item(0) !== 'alpha') throw Error('value');
            list.toggle('beta', undefined);
            if (list.contains('beta')) throw Error('toggle undefined');
            b.className = 'one\u000btwo';
            if (list.length !== 1 || !list.contains('one\u000btwo')) throw Error('vertical tab');
            let threw = false; try { list.contains(); } catch { threw = true; }
            if (!threw) throw Error('arguments');
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.patches[0].class.as_deref(), Some("one\u{b}two"));
    }

    #[test]
    fn changed_id_is_reported_and_used_by_selectors() {
        let (_, reply) = run(r#"
            const button = document.getElementById('btn');
            button.id = 'updated';
            if (document.getElementById('updated') !== button || document.getElementById('btn'))
                throw Error('id selector');
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.patches[0].id.as_deref(), Some("updated"));
    }
    #[test]
    fn id_and_class_properties_preserve_empty_attribute_presence() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "div".into(), ..Default::default() }],
            scripts: vec![r#"
                const e = document.querySelector('div');
                if (e.id !== '' || e.className !== '' || e.hasAttribute('id') || e.hasAttribute('class')) throw Error('initial');
                e.id = ''; e.className = '';
                if (!e.hasAttribute('id') || !e.hasAttribute('class') || e.getAttribute('id') !== '' || !e.matches('[id][class]')) throw Error('empty');
                e.removeAttribute('id'); e.removeAttribute('class');
                if (e.id !== '' || e.className !== '' || e.hasAttribute('id') || e.hasAttribute('class')) throw Error('remove');
                e.id = null; e.className = 12;
                if (e.getAttribute('id') !== 'null' || e.getAttribute('class') !== '12' || document.getElementById('null') !== e) throw Error('conversion');
                e.id = ''; e.className = '';
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let attributes = &reply.patches[0].attributes;
        assert!(attributes.contains(&("id".into(), Some("".into()))));
        assert!(attributes.contains(&("class".into(), Some("".into()))));
    }
    #[test]
    fn attribute_reads_preserve_values_and_reflect_id_and_class() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element {
                tag: "input".into(), id: "field".into(), class: "blue".into(),
                attributes: vec![("name".into(), "email".into()), ("disabled".into(), "".into()),
                    ("__proto__".into(), "safe".into()), ("id".into(), "field".into()), ("class".into(), "blue".into()),
                    ("data-note".into(), "a,b > c".into())],
                ..Default::default()
            }],
            scripts: vec![r#"
                const e = document.getElementById('field');
                if (e.getAttribute('NAME') !== 'email' || e.getAttribute('disabled') !== '' || !e.hasAttribute('disabled')) throw Error('attributes');
                if (e.getAttribute('__proto__') !== 'safe' || e.getAttribute('missing') !== null || e.hasAttribute('missing')) throw Error('missing');
                if (document.querySelector('input[name=email][disabled]') !== e || !e.matches('[name="EMAIL" i]') ||
                    e.matches('[name="EMAIL"]') || e.matches('[missing]')) throw Error('attribute selector');
                if (document.querySelector('[data-note="a,b > c"], .missing') !== e || !e.matches('[disabled=""]')) throw Error('quoted selector');
                e.id = 'new'; e.className = 'active';
                if (e.getAttribute('id') !== 'new' || e.getAttribute('class') !== 'active' || !e.matches('[id=new][class=active]')) throw Error('reflection');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn attribute_names_preserve_order_and_reflect_mutations() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "div".into(), attributes: vec![("data-one".into(), "a".into()), ("123".into(), "x".into()), ("data-two".into(), "b".into())], ..Default::default() },
                Element { tag: "span".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const e = document.querySelector('div'), empty = document.querySelector('span');
                if (!e.hasAttributes() || empty.hasAttributes()) throw Error('presence');
                const snapshot = e.getAttributeNames();
                if (snapshot.join('|') !== 'data-one|123|data-two') throw Error('initial order');
                e.removeAttribute('data-one'); e.setAttribute('data-one', 'new'); e.id = '';
                if (e.getAttributeNames().join('|') !== '123|data-two|data-one|id' || snapshot.join('|') !== 'data-one|123|data-two') throw Error('mutation order');
                empty.className = ''; if (!empty.hasAttributes()) throw Error('empty attribute');
                empty.removeAttribute('class'); if (empty.hasAttributes()) throw Error('removed');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn attribute_selector_operators_and_empty_values() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element {
                tag: "div".into(), id: "item".into(),
                attributes: vec![("data-tags".into(), "alpha beta".into()),
                    ("lang".into(), "en-US".into()), ("title".into(), "Hello World".into())],
                ..Default::default()
            }],
            scripts: vec![r#"
                const e = document.getElementById('item');
                if (!e.matches('[data-tags~=beta][lang|=en][title^=Hello][title$=World][title*=lo]')) throw Error('operators');
                if (!e.matches('[title^=hello i][title$=WORLD i][title*=LO i]')) throw Error('case');
                if (e.matches('[data-tags~=alp]') || e.matches('[lang|=e]') || e.matches('[title^=""]') ||
                    e.matches('[title$=""]') || e.matches('[title*=""]') || e.matches('[data-tags~=""]')) throw Error('false match');
                e.setAttribute('data-tags', 'gamma delta');
                if (e.matches('[data-tags~=beta]') || !e.matches('[data-tags~=delta]')) throw Error('mutation');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn attribute_writes_update_reads_selectors_and_patches() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element {
                tag: "button".into(), id: "old".into(),
                attributes: vec![("id".into(), "old".into()), ("disabled".into(), "".into())],
                ..Default::default()
            }],
            scripts: vec![r#"
                const b = document.getElementById('old');
                b.setAttribute('DATA-STATE', 'ready');
                b.setAttribute('class', 'active');
                b.removeAttribute('disabled');
                b.removeAttribute('id');
                if (!b.matches('[data-state=ready].active') || b.hasAttribute('disabled') || b.getAttribute('id') !== null) throw Error('mutation');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let patch = &reply.patches[0];
        assert!(patch.attributes.contains(&("data-state".into(), Some("ready".into()))));
        assert!(patch.attributes.contains(&("class".into(), Some("active".into()))));
        assert!(patch.attributes.contains(&("disabled".into(), None)));
        assert!(patch.attributes.contains(&("id".into(), None)));
    }
    #[test]
    fn toggle_attribute_updates_state_and_preserves_existing_value() {
        let (_, reply) = run(r#"
            const button = document.getElementById('btn');
            if (!button.toggleAttribute('DISABLED') || !button.disabled || button.getAttribute('disabled') !== '') throw Error('add');
            button.setAttribute('data-state', 'ready');
            if (!button.toggleAttribute('data-state', true) || button.getAttribute('data-state') !== 'ready') throw Error('keep');
            if (button.toggleAttribute('disabled', false) || button.disabled || button.hasAttribute('disabled')) throw Error('remove');
            if (button.toggleAttribute('missing', false) || button.hasAttribute('missing')) throw Error('absent');
            if (!button.toggleAttribute('missing', undefined) || !button.hasAttribute('missing')) throw Error('undefined');
            try { button.toggleAttribute('bad name', false); throw Error('accepted invalid name'); } catch (e) { if (e.message === 'accepted invalid name') throw e; }
        "#);
        assert_eq!(reply.errors, 0);
        let attributes = &reply.patches[0].attributes;
        assert!(attributes.contains(&("disabled".into(), None)));
        assert!(attributes.contains(&("data-state".into(), Some("ready".into()))));
        assert!(attributes.contains(&("missing".into(), Some("".into()))));
    }
    #[test]
    fn common_string_properties_reflect_attributes() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "field".into(), attributes: vec![("name".into(), "email".into()), ("title".into(), "Old".into())], ..Default::default() },
                Element { tag: "label".into(), id: "label".into(), ..Default::default() },
                Element { tag: "div".into(), id: "other".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const e = document.getElementById('field');
                const label = document.getElementById('label');
                const other = document.getElementById('other');
                if (e.name !== 'email' || e.title !== 'Old' || e.placeholder !== '' || e.lang !== '') throw Error('initial');
                e.name = 'contact'; e.placeholder = 'Your email'; e.title = 42; e.lang = 'pt-BR';
                label.htmlFor = 'field';
                if (e.getAttribute('name') !== 'contact' || e.getAttribute('placeholder') !== 'Your email' ||
                    e.getAttribute('title') !== '42' || e.getAttribute('lang') !== 'pt-BR' ||
                    label.getAttribute('for') !== 'field' || !e.matches('[name=contact]')) throw Error('writes');
                e.setAttribute('name', 'updated'); e.removeAttribute('placeholder'); label.removeAttribute('for');
                if (e.name !== 'updated' || e.placeholder !== '' || label.htmlFor !== '' ||
                    other.name !== undefined || other.placeholder !== undefined) throw Error('reads');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let patch = &reply.patches[0];
        assert!(patch.attributes.contains(&("name".into(), Some("updated".into()))));
        assert!(patch.attributes.contains(&("placeholder".into(), None)));
        assert!(patch.attributes.contains(&("title".into(), Some("42".into()))));
        assert!(patch.attributes.contains(&("lang".into(), Some("pt-BR".into()))));
    }
    #[test]
    fn input_value_and_default_value_track_dirty_state() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "field".into(),
                    attributes: vec![("value".into(), "initial".into())], ..Default::default() },
                Element { tag: "input".into(), id: "clean".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const e = document.getElementById('field');
                if (e.value !== 'initial' || e.defaultValue !== 'initial') throw Error('initial');
                e.defaultValue = 'base';
                if (e.value !== 'base' || e.defaultValue !== 'base') throw Error('default before edit');
                e.value = 'user';
                e.defaultValue = 'next';
                if (e.value !== 'user' || e.defaultValue !== 'next') throw Error('dirty default write');
                e.setAttribute('value', 'last');
                if (e.value !== 'user' || e.defaultValue !== 'last') throw Error('dirty attribute write');
                e.value = 7;
                if (e.value !== '7') throw Error('DOMString value');
                const clean = document.getElementById('clean');
                clean.setAttribute('value', 'attribute');
                if (clean.value !== 'attribute' || clean.defaultValue !== 'attribute') throw Error('clean attribute');
                clean.removeAttribute('value');
                if (clean.value !== '') throw Error('clean remove');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.patches[0].attributes.contains(&("value".into(), Some("last".into()))));
    }
    #[test]
    fn input_value_sanitization_follows_type() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "number".into(), attributes: vec![("type".into(), "number".into())], ..Default::default() },
                Element { tag: "input".into(), id: "color".into(), attributes: vec![("type".into(), "color".into()), ("value".into(), "#A0b1C2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "date".into(), attributes: vec![("type".into(), "date".into()), ("value".into(), "2023-02-29".into())], ..Default::default() },
                Element { tag: "input".into(), id: "range".into(), attributes: vec![("type".into(), "range".into()), ("min".into(), "10".into()), ("max".into(), "20".into())], ..Default::default() },
                Element { tag: "input".into(), id: "type-change".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const number = document.getElementById('number'), color = document.getElementById('color');
                const date = document.getElementById('date'), range = document.getElementById('range');
                const typeChange = document.getElementById('type-change');
                if (color.value !== '#a0b1c2' || color.defaultValue !== '#A0b1C2') throw Error('color normalization');
                if (date.value !== '' || date.defaultValue !== '2023-02-29') throw Error('date invalid');
                if (range.value !== '15') throw Error('range default');
                number.value = 'not a number';
                if (number.value !== '') throw Error('number setter');
                number.value = '12.5';
                if (number.value !== '12.5') throw Error('number valid');
                typeChange.type = 'text'; typeChange.defaultValue = 'not numeric';
                typeChange.type = 'number';
                if (typeChange.value !== '' || typeChange.defaultValue !== 'not numeric') throw Error('type change sanitization');
                range.value = '99';
                if (range.value !== '20') throw Error('range clamp');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn dataset_reflects_data_attributes_and_enumerates_names() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "div".into(), id: "item".into(),
                attributes: vec![("data-user-id".into(), "7".into()), ("data-empty".into(), "".into())], ..Default::default() }],
            scripts: vec![r#"
                const e = document.getElementById('item'), data = e.dataset;
                if (data !== e.dataset || data.userId !== '7' || data.empty !== '' || data.missing !== undefined || !('userId' in data)) throw Error('initial');
                if (Object.keys(data).sort().join(',') !== 'empty,userId') throw Error('keys');
                data.userId = 42; data.readyNow = true;
                if (e.getAttribute('data-user-id') !== '42' || e.getAttribute('data-ready-now') !== 'true' || !e.matches('[data-ready-now=true]')) throw Error('write');
                e.setAttribute('data-user-id', '9'); e.removeAttribute('data-empty');
                if (data.userId !== '9' || 'empty' in data || data['user-id'] !== undefined) throw Error('attribute');
                delete data.readyNow;
                if (e.hasAttribute('data-ready-now') || 'readyNow' in data) throw Error('delete');
                try { data['bad-name'] = 1; throw Error('accepted'); } catch (e) { if (e.message === 'accepted') throw e; }
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let attributes = &reply.patches[0].attributes;
        assert!(attributes.contains(&("data-user-id".into(), Some("9".into()))));
        assert!(attributes.contains(&("data-empty".into(), None)));
        assert!(attributes.contains(&("data-ready-now".into(), None)));
    }
    #[test]
    fn get_elements_by_name_matches_attribute_and_document_order() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "first".into(), attributes: vec![("name".into(), "choice".into())], ..Default::default() },
                Element { tag: "div".into(), id: "second".into(), attributes: vec![("name".into(), "choice".into())], ..Default::default() },
                Element { tag: "input".into(), id: "empty".into(), attributes: vec![("name".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "missing".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const first = document.getElementById('first'), second = document.getElementById('second');
                let matches = document.getElementsByName('choice');
                if (matches.length !== 2 || matches[0] !== first || matches[1] !== second) throw Error('order');
                if (matches.item(1) !== second || matches.item(2) !== null || matches.item(-1) !== null) throw Error('item');
                const inputs = document.getElementsByTagName('input');
                if (inputs.namedItem('first') !== first || inputs.namedItem('choice') !== first ||
                    inputs.namedItem('') !== null || inputs.namedItem('absent') !== null || inputs.item(99) !== null) throw Error('namedItem');
                if (document.querySelectorAll('input').item(0) !== first) throw Error('query item');
                if (document.getElementsByName('Choice').length !== 0 || document.getElementsByName('').length !== 1) throw Error('matching');
                first.name = 'other'; second.removeAttribute('name');
                if (document.getElementsByName('choice').length !== 0 || document.getElementsByName('other')[0] !== first) throw Error('mutation');
                if (first.getElementsByName !== undefined) throw Error('element method');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn hidden_reflects_attribute_and_property() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element {
                tag: "div".into(), id: "item".into(),
                attributes: vec![("hidden".into(), "".into())], ..Default::default()
            }],
            scripts: vec![r#"
                const e = document.getElementById('item');
                if (e.hidden !== true || !e.matches('[hidden]')) throw Error('initial hidden');
                e.hidden = false;
                if (e.hidden !== false || e.hasAttribute('hidden') || e.matches('[hidden]')) throw Error('unhide');
                e.setAttribute('hidden', 'until-found');
                if (e.hidden !== 'until-found') throw Error('until found');
                e.hidden = true;
                if (e.hidden !== true || e.getAttribute('hidden') !== '') throw Error('hide');
                e.removeAttribute('hidden');
                if (e.hidden !== false) throw Error('remove');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.patches[0].attributes.contains(&("hidden".into(), None)));
    }
    #[test]
    fn form_boolean_properties_reflect_attributes() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "field".into(), attributes: vec![("disabled".into(), "".into())], ..Default::default() },
                Element { tag: "div".into(), id: "other".into(), ..Default::default() },
                Element { tag: "button".into(), id: "send".into(), attributes: vec![("type".into(), "nonsense".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const field = document.getElementById('field'), send = document.getElementById('send');
                if (field.type !== 'text' || send.type !== 'submit') throw Error('type defaults');
                field.type = 'NUMBER'; send.type = 'reset';
                if (field.type !== 'number' || send.type !== 'reset') throw Error('type reflection');
                field.type = 'unknown'; send.setAttribute('type', 'unknown');
                if (field.type !== 'text' || send.type !== 'submit') throw Error('type fallback');
                if (!field.disabled || field.required || field.readOnly || field.multiple) throw Error('initial');
                field.disabled = false; field.required = true; field.readOnly = true; field.multiple = true;
                if (field.hasAttribute('disabled') || !field.matches('[required][readonly][multiple]')) throw Error('set');
                field.setAttribute('disabled', '');
                if (!field.disabled) throw Error('attribute set');
                field.removeAttribute('disabled');
                if (field.disabled || document.getElementById('other').disabled !== undefined) throw Error('attribute remove');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let patch = &reply.patches[0];
        assert!(patch.attributes.contains(&("disabled".into(), None)));
        for name in ["required", "readonly", "multiple"] {
            assert!(patch.attributes.contains(&(name.into(), Some("".into()))));
        }
    }
    #[test]
    fn forms_and_controls_follow_form_ownership() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "outer".into(), ..Default::default() },
                Element { tag: "input".into(), id: "first".into(), parent: Some(0), attributes: vec![("name".into(), "alpha".into())], ..Default::default() },
                Element { tag: "input".into(), id: "invalid".into(), parent: Some(0), attributes: vec![("form".into(), "missing".into())], ..Default::default() },
                Element { tag: "fieldset".into(), id: "group".into(), parent: Some(0), ..Default::default() },
                Element { tag: "button".into(), id: "button".into(), parent: Some(3), ..Default::default() },
                Element { tag: "input".into(), id: "image".into(), parent: Some(0), attributes: vec![("type".into(), "image".into())], ..Default::default() },
                Element { tag: "form".into(), id: "other".into(), ..Default::default() },
                Element { tag: "input".into(), id: "external".into(), attributes: vec![("form".into(), "outer".into())], ..Default::default() },
                Element { tag: "input".into(), id: "reassigned".into(), parent: Some(0), attributes: vec![("form".into(), "other".into())], ..Default::default() },
                Element { tag: "div".into(), id: "duplicate".into(), ..Default::default() },
                Element { tag: "form".into(), id: "duplicate".into(), ..Default::default() },
                Element { tag: "input".into(), id: "collision".into(), attributes: vec![("form".into(), "duplicate".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const forms = document.forms, f = document.getElementById('outer'), other = document.getElementById('other');
                const first = document.getElementById('first'), invalid = document.getElementById('invalid');
                const external = document.getElementById('external'), reassigned = document.getElementById('reassigned');
                const elements = f.elements;
                if (forms.length !== 3 || forms.outer !== f || elements !== f.elements || f.length !== 4 ||
                    [...elements].map(e => e.id).join(',') !== 'first,group,button,external' || elements.namedItem('alpha') !== first) throw Error('initial');
                if (first.form !== f || invalid.form !== null || external.form !== f || reassigned.form !== other ||
                    document.getElementById('image').form !== f || document.getElementById('collision').form !== null) throw Error('owners');
                invalid.removeAttribute('form'); external.setAttribute('form', 'other'); reassigned.setAttribute('form', 'missing');
                if (invalid.form !== f || external.form !== other || reassigned.form !== null || f.length !== 4 ||
                    [...elements].map(e => e.id).join(',') !== 'first,invalid,group,button' || other.elements[0] !== external) throw Error('live ownership');
                f.id = 'renamed';
                if (forms.renamed !== f || forms.outer !== undefined || invalid.form !== f) throw Error('form id');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn form_reset_restores_defaults_and_can_be_canceled() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "text".into(), parent: Some(0), value: "edited".into(), attributes: vec![("value".into(), "original".into())], ..Default::default() },
                Element { tag: "input".into(), id: "check".into(), parent: Some(0), checked: Some(false), attributes: vec![("type".into(), "checkbox".into()), ("checked".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "external".into(), value: "changed".into(), attributes: vec![("form".into(), "f".into()), ("value".into(), "outside".into())], ..Default::default() },
                Element { tag: "textarea".into(), id: "area".into(), parent: Some(0), text: "default text".into(), value: "edited text".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const form = document.getElementById('f'), text = document.getElementById('text');
                const check = document.getElementById('check'), external = document.getElementById('external');
                const area = document.getElementById('area');
                const events = [];
                document.addEventListener('reset', event => {
                    if (event.target !== form || !event.bubbles || !event.cancelable) throw Error('reset event');
                    events.push('document');
                });
                form.addEventListener('reset', () => events.push('form'));
                if (form.reset() !== undefined) throw Error('return value');
                if (text.value !== 'original' || !check.checked || external.value !== 'outside' || area.value !== 'default text') throw Error('restore');
                if (events.join(',') !== 'form,document') throw Error('event path');
                text.value = 'keep'; area.value = 'keep area';
                form.addEventListener('reset', event => event.preventDefault(), { once: true });
                form.reset();
                if (text.value !== 'keep' || area.value !== 'keep area') throw Error('cancel');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn reset_button_click_runs_cancellable_form_reset() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "field".into(), parent: Some(0), value: "changed".into(), attributes: vec![("value".into(), "base".into())], ..Default::default() },
                Element { tag: "button".into(), id: "reset".into(), parent: Some(0), attributes: vec![("type".into(), "reset".into())], ..Default::default() },
                Element { tag: "input".into(), id: "cancel".into(), parent: Some(0), attributes: vec![("type".into(), "reset".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                document.getElementById('cancel').addEventListener('click', event => event.preventDefault());
            "#.into()],
        }).unwrap();
        let reset = dom.click_with_values(vec![2, 0], vec![], vec![]).unwrap();
        assert!(!reset.default_prevented);
        assert_eq!(val(&dom.els[1], "value", &mut dom.c).unwrap().as_string().unwrap().to_std_string_escaped(), "base");
        dom.c.eval(Source::from_bytes("document.getElementById('field').value = 'keep';")).unwrap();
        let canceled = dom.click_with_values(vec![3, 0], vec![], vec![]).unwrap();
        assert!(canceled.default_prevented);
        assert_eq!(val(&dom.els[1], "value", &mut dom.c).unwrap().as_string().unwrap().to_std_string_escaped(), "keep");
    }
    #[test]
    fn request_submit_validates_and_preserves_submitter() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "required".into(), parent: Some(0), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "button".into(), id: "send".into(), parent: Some(0), attributes: vec![("type".into(), "submit".into())], ..Default::default() },
                Element { tag: "button".into(), id: "bypass".into(), parent: Some(0), attributes: vec![("type".into(), "submit".into()), ("formnovalidate".into(), "".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const form = document.getElementById('f'), send = document.getElementById('send');
                const bypass = document.getElementById('bypass'), events = [];
                form.addEventListener('submit', event => { events.push(event.submitter ? event.submitter.id : 'none'); event.preventDefault(); });
                form.requestSubmit(); form.requestSubmit(send);
                if (events.length !== 0) throw Error('invalid request submitted');
                if (form.requestSubmit(bypass) !== undefined || events.join(',') !== 'bypass') throw Error('bypass submitter');
                form.submit();
                if (events.join(',') !== 'bypass') throw Error('submit method event');
                try { form.requestSubmit(document.getElementById('required')); throw Error('accepted invalid submitter'); }
                catch (error) { if (error.message === 'accepted invalid submitter') throw error; }
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.submission.is_some_and(|submission| submission.form == 0 && submission.submitter.is_none() && !submission.canceled));
    }
    #[test]
    fn form_duplicate_names_expose_live_radio_node_list() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "choice-form".into(), ..Default::default() },
                Element { tag: "input".into(), id: "red".into(), parent: Some(0), value: "red".into(), checked: Some(true), attributes: vec![("type".into(), "radio".into()), ("name".into(), "color".into()), ("checked".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "blue".into(), parent: Some(0), value: "blue".into(), checked: Some(false), attributes: vec![("type".into(), "radio".into()), ("name".into(), "color".into())], ..Default::default() },
                Element { tag: "input".into(), id: "note".into(), parent: Some(0), attributes: vec![("name".into(), "color".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const f = document.getElementById('choice-form'), red = document.getElementById('red'), blue = document.getElementById('blue');
                const radios = f.elements.namedItem('color');
                if (Object.prototype.toString.call(radios) !== '[object RadioNodeList]' || radios.length !== 3 || radios.value !== 'red' || radios[1] !== blue) throw Error('initial');
                radios.value = 'blue';
                if (radios.value !== 'blue' || !blue.checked || red.checked) throw Error('select');
                radios.value = 'missing'; if (!blue.checked) throw Error('missing');
                blue.name = 'other';
                if (radios.length !== 2 || radios.value !== '' || [...radios].map(e => e.id).join(',') !== 'red,note') throw Error('live');
                document.getElementById('note').name = 'other';
                if (f.elements.namedItem('color') !== red || radios.length !== 1) throw Error('single');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.patches.iter().any(|p| p.index == 1 && p.checked == Some(false)));
        assert!(reply.patches.iter().any(|p| p.index == 2 && p.checked == Some(true)));
    }
    #[test]
    fn form_data_builds_and_mutates_string_entries() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "first".into(), parent: Some(0), value: "one".into(), attributes: vec![("name".into(), "item".into())], ..Default::default() },
                Element { tag: "input".into(), id: "unchecked".into(), parent: Some(0), value: "no".into(), attributes: vec![("type".into(), "checkbox".into()), ("name".into(), "flag".into())], checked: Some(false), ..Default::default() },
                Element { tag: "input".into(), id: "checked".into(), parent: Some(0), value: "yes".into(), attributes: vec![("type".into(), "checkbox".into()), ("name".into(), "flag".into())], checked: Some(true), ..Default::default() },
                Element { tag: "input".into(), id: "disabled".into(), parent: Some(0), value: "skip".into(), attributes: vec![("name".into(), "disabled".into()), ("disabled".into(), "".into())], ..Default::default() },
                Element { tag: "textarea".into(), id: "note".into(), parent: Some(0), value: "memo".into(), attributes: vec![("name".into(), "note".into())], ..Default::default() },
                Element { tag: "button".into(), id: "send".into(), parent: Some(0), value: "go".into(), attributes: vec![("name".into(), "action".into())], ..Default::default() },
                Element { tag: "input".into(), id: "external".into(), value: "out".into(), attributes: vec![("form".into(), "f".into()), ("name".into(), "external".into())], ..Default::default() },
                Element { tag: "fieldset".into(), parent: Some(0), attributes: vec![("disabled".into(), "".into())], ..Default::default() },
                Element { tag: "legend".into(), parent: Some(8), ..Default::default() },
                Element { tag: "input".into(), id: "legend-control".into(), parent: Some(9), value: "keep".into(), attributes: vec![("name".into(), "legend".into())], ..Default::default() },
                Element { tag: "input".into(), id: "fieldset-control".into(), parent: Some(8), value: "skip".into(), attributes: vec![("name".into(), "fieldset".into())], ..Default::default() },
                Element { tag: "input".into(), id: "default-checkbox".into(), parent: Some(0), checked: Some(true), attributes: vec![("type".into(), "checkbox".into()), ("name".into(), "defaultFlag".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const form = document.getElementById('f'), send = document.getElementById('send');
                const data = new FormData(form, send);
                if (Object.prototype.toString.call(data) !== '[object FormData]' ||
                    [...data].map(pair => pair.join('=')).join(',') !== 'item=one,flag=yes,note=memo,action=go,external=out,legend=keep,defaultFlag=on' ||
                    document.getElementById('default-checkbox').value !== 'on') throw Error('construct entries');
                const withoutSubmitter = new FormData(form);
                if (withoutSubmitter.has('action') || withoutSubmitter.get('disabled') !== null || withoutSubmitter.get('fieldset') !== null ||
                    withoutSubmitter.get('external') !== 'out' || withoutSubmitter.get('legend') !== 'keep') throw Error('successful controls');
                data.append('item', 2);
                if (data.get('item') !== 'one' || data.getAll('item').join(',') !== 'one,2') throw Error('append and get');
                data.set('item', 'updated');
                if (data.getAll('item').join(',') !== 'updated') throw Error('set replaces duplicates');
                let visited = [];
                data.forEach((value, name, owner) => { if (owner !== data) throw Error('forEach owner'); visited.push(name + ':' + value); });
                if (!visited.includes('item:updated')) throw Error('forEach');
                data.delete('flag'); if (data.has('flag')) throw Error('delete');
                document.title = 'formdata';
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("formdata"));
    }
    #[test]
    fn checked_radio_updates_group_without_dirtying_other_radios() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "a".into(), ..Default::default() },
                Element { tag: "input".into(), id: "one".into(), parent: Some(0), checked: Some(true), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into()), ("checked".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "two".into(), parent: Some(0), checked: Some(false), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into())], ..Default::default() },
                Element { tag: "form".into(), id: "b".into(), ..Default::default() },
                Element { tag: "input".into(), id: "other".into(), parent: Some(3), checked: Some(true), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into()), ("checked".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "external".into(), checked: Some(false), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into()), ("form".into(), "a".into())], ..Default::default() },
                Element { tag: "input".into(), id: "unnamed1".into(), checked: Some(false), attributes: vec![("type".into(), "radio".into())], ..Default::default() },
                Element { tag: "input".into(), id: "unnamed2".into(), checked: Some(false), attributes: vec![("type".into(), "radio".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const one = document.getElementById('one'), two = document.getElementById('two');
                const other = document.getElementById('other'), external = document.getElementById('external');
                two.checked = true;
                if (one.checked || !two.checked || !other.checked) throw Error('same owner');
                external.checked = true;
                if (two.checked || !external.checked || !other.checked) throw Error('external');
                other.setAttribute('form', 'a');
                if (external.checked || !other.checked || other.form !== document.getElementById('a')) throw Error('regroup');
                one.defaultChecked = false; one.defaultChecked = true;
                if (!one.checked || other.checked) throw Error('clean default');
                const u1 = document.getElementById('unnamed1'), u2 = document.getElementById('unnamed2');
                u1.checked = true; u2.checked = true;
                if (!u1.checked || !u2.checked) throw Error('unnamed');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn required_controls_custom_validity_and_form_checks() {
        let (mut dom, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "text".into(), parent: Some(0), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "check".into(), parent: Some(0), attributes: vec![("type".into(), "checkbox".into()), ("required".into(), "".into())], checked: Some(false), ..Default::default() },
                Element { tag: "input".into(), id: "radio-a".into(), parent: Some(0), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into()), ("required".into(), "".into())], checked: Some(false), ..Default::default() },
                Element { tag: "input".into(), id: "radio-b".into(), parent: Some(0), attributes: vec![("type".into(), "radio".into()), ("name".into(), "choice".into())], checked: Some(true), ..Default::default() },
                Element { tag: "button".into(), id: "bypass".into(), parent: Some(0), attributes: vec![("type".into(), "submit".into()), ("formnovalidate".into(), "".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const form = document.getElementById('f');
                const text = document.getElementById('text'), check = document.getElementById('check');
                const a = document.getElementById('radio-a'), b = document.getElementById('radio-b');
                const savedValidity = text.validity;
                let invalid = 0, captured = 0;
                text.addEventListener('invalid', event => { invalid++; if (event.bubbles || event.target !== text) throw Error('invalid event'); });
                form.addEventListener('invalid', event => { captured++; if (event.target !== text || event.eventPhase !== Event.CAPTURING_PHASE) throw Error('invalid capture'); }, true);
                if (!text.willValidate || text.validity.valid || !text.validity.valueMissing || !text.validationMessage) throw Error('required text');
                if (text.checkValidity() || invalid !== 1 || captured !== 1) throw Error('checkValidity event');
                text.setCustomValidity('custom'); text.value = 'done';
                if (text.validity.valid || !text.validity.customError || text.validationMessage !== 'custom' || savedValidity.valueMissing) throw Error('custom invalid');
                text.setCustomValidity(''); if (!text.checkValidity()) throw Error('custom clear');
                if (check.checkValidity() || !check.validity.valueMissing || form.checkValidity()) throw Error('required checkbox');
                check.checked = true; if (!check.checkValidity()) throw Error('checkbox checked');
                if (!a.validity.valid || !b.validity.valid) throw Error('radio group checked');
                b.checked = false; if (!a.validity.valueMissing || !b.validity.valueMissing) throw Error('radio group missing');
                b.checked = true; if (!form.reportValidity()) throw Error('form report');
                text.value = '';
                b.name = 'other';
                if (!a.validity.valueMissing || b.validity.valueMissing) throw Error('radio group follows name mutation');
                form.addEventListener('submit', () => { document.title = 'invalid form submitted'; });
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        let submit = dom.event("submit", vec![0]).unwrap();
        assert!(submit.default_prevented);
        assert!(submit.title.is_none());
        let bypass = dom.event_with_submitter("submit", vec![0], Some(5)).unwrap();
        assert!(!bypass.default_prevented);
        assert_eq!(bypass.title.as_deref(), Some("invalid form submitted"));
    }
    #[test]
    fn validation_excludes_disabled_fieldsets_except_first_legend_and_readonly_text() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "fieldset".into(), id: "disabled".into(), attributes: vec![("disabled".into(), "".into())], ..Default::default() },
                Element { tag: "legend".into(), parent: Some(0), ..Default::default() },
                Element { tag: "input".into(), id: "first".into(), parent: Some(1), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "outside".into(), parent: Some(0), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "fieldset".into(), id: "active".into(), ..Default::default() },
                Element { tag: "fieldset".into(), id: "nested-disabled".into(), parent: Some(4), attributes: vec![("disabled".into(), "".into())], ..Default::default() },
                Element { tag: "legend".into(), parent: Some(5), ..Default::default() },
                Element { tag: "input".into(), id: "nested-first".into(), parent: Some(6), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "nested-outside".into(), parent: Some(5), attributes: vec![("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "readonly-text".into(), attributes: vec![("readonly".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "readonly-checkbox".into(), attributes: vec![("readonly".into(), "".into()), ("type".into(), "checkbox".into())], ..Default::default() },
                Element { tag: "input".into(), id: "readonly-number".into(), attributes: vec![("readonly".into(), "".into()), ("type".into(), "number".into())], ..Default::default() },
                Element { tag: "input".into(), id: "readonly-date".into(), attributes: vec![("readonly".into(), "".into()), ("type".into(), "date".into())], ..Default::default() },
                Element { tag: "input".into(), id: "fallback-readonly".into(), attributes: vec![("readonly".into(), "".into()), ("type".into(), "not-a-type".into())], ..Default::default() },
                Element { tag: "input".into(), id: "fallback-pattern".into(), value: "abc".into(), attributes: vec![("type".into(), "not-a-type".into()), ("pattern".into(), "[0-9]+".into())], ..Default::default() },
                Element { tag: "button".into(), id: "submit-button".into(), ..Default::default() },
                Element { tag: "button".into(), id: "plain-button".into(), attributes: vec![("type".into(), "button".into())], ..Default::default() },
                Element { tag: "button".into(), id: "reset-button".into(), attributes: vec![("type".into(), "reset".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const first = document.getElementById('first'), outside = document.getElementById('outside');
                const nestedFirst = document.getElementById('nested-first'), nestedOutside = document.getElementById('nested-outside');
                if (!first.willValidate || first.validity.valid || !first.validity.valueMissing) throw Error('first legend participates');
                if (outside.willValidate || !outside.validity.valid || !outside.checkValidity()) throw Error('disabled fieldset excludes control');
                if (!nestedFirst.willValidate || nestedOutside.willValidate) throw Error('nested first legend exception');
                if (document.getElementById('readonly-text').willValidate) throw Error('readonly text excluded');
                if (!document.getElementById('readonly-checkbox').willValidate) throw Error('readonly checkbox participates');
                if (!document.getElementById('readonly-number').willValidate || !document.getElementById('readonly-date').willValidate) throw Error('readonly does not apply to other types');
                if (document.getElementById('fallback-readonly').willValidate || !document.getElementById('fallback-pattern').validity.patternMismatch) throw Error('invalid type falls back to text');
                if (!document.getElementById('submit-button').willValidate || document.getElementById('plain-button').willValidate || document.getElementById('reset-button').willValidate) throw Error('only submit buttons validate');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn email_url_length_and_number_constraints_update_validity() {
        let (mut dom, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "email".into(), parent: Some(0), value: "bad".into(), attributes: vec![("type".into(), "email".into())], ..Default::default() },
                Element { tag: "input".into(), id: "emails".into(), parent: Some(0), value: "a@example.org, bad".into(), attributes: vec![("type".into(), "email".into()), ("multiple".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "url".into(), parent: Some(0), value: "not a URL".into(), attributes: vec![("type".into(), "url".into())], ..Default::default() },
                Element { tag: "input".into(), id: "long".into(), parent: Some(0), value: "abcde".into(), attributes: vec![("type".into(), "text".into()), ("maxlength".into(), "4".into())], ..Default::default() },
                Element { tag: "input".into(), id: "short".into(), parent: Some(0), value: "ab".into(), attributes: vec![("type".into(), "text".into()), ("minlength".into(), "3".into())], ..Default::default() },
                Element { tag: "input".into(), id: "step".into(), parent: Some(0), value: "4".into(), attributes: vec![("type".into(), "number".into()), ("min".into(), "1".into()), ("max".into(), "5".into()), ("step".into(), "2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "under".into(), parent: Some(0), value: "5".into(), attributes: vec![("type".into(), "number".into()), ("min".into(), "10".into())], ..Default::default() },
                Element { tag: "input".into(), id: "bad".into(), parent: Some(0), value: "not-number".into(), attributes: vec![("type".into(), "number".into())], ..Default::default() },
                Element { tag: "input".into(), id: "required-range".into(), parent: Some(0), attributes: vec![("type".into(), "range".into()), ("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "required-color".into(), parent: Some(0), attributes: vec![("type".into(), "color".into()), ("required".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "range-clamp".into(), parent: Some(0), value: "150".into(), attributes: vec![("type".into(), "range".into())], ..Default::default() },
                Element { tag: "input".into(), id: "range-bad".into(), parent: Some(0), value: "not-number".into(), attributes: vec![("type".into(), "range".into())], ..Default::default() },
                Element { tag: "input".into(), id: "range-default".into(), parent: Some(0), attributes: vec![("type".into(), "range".into())], ..Default::default() },
                Element { tag: "input".into(), id: "range-midpoint".into(), parent: Some(0), attributes: vec![("type".into(), "range".into()), ("min".into(), "2".into()), ("max".into(), "8".into()), ("step".into(), "2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "date-step".into(), parent: Some(0), value: "2024-02-29".into(), attributes: vec![("type".into(), "date".into()), ("min".into(), "2024-02-28".into()), ("max".into(), "2024-03-02".into()), ("step".into(), "2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "date-under".into(), parent: Some(0), value: "2024-02-27".into(), attributes: vec![("type".into(), "date".into()), ("min".into(), "2024-02-28".into())], ..Default::default() },
                Element { tag: "input".into(), id: "date-invalid".into(), parent: Some(0), value: "2023-02-29".into(), attributes: vec![("type".into(), "date".into())], ..Default::default() },
                Element { tag: "input".into(), id: "time-step".into(), parent: Some(0), value: "12:20".into(), attributes: vec![("type".into(), "time".into()), ("min".into(), "12:00".into()), ("max".into(), "13:00".into()), ("step".into(), "900".into())], ..Default::default() },
                Element { tag: "input".into(), id: "time-under".into(), parent: Some(0), value: "11:59".into(), attributes: vec![("type".into(), "time".into()), ("min".into(), "12:00".into())], ..Default::default() },
                Element { tag: "input".into(), id: "time-invalid".into(), parent: Some(0), value: "24:00".into(), attributes: vec![("type".into(), "time".into())], ..Default::default() },
                Element { tag: "input".into(), id: "month-step".into(), parent: Some(0), value: "2024-04".into(), attributes: vec![("type".into(), "month".into()), ("min".into(), "2024-01".into()), ("max".into(), "2024-06".into()), ("step".into(), "2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "month-invalid".into(), parent: Some(0), value: "2024-13".into(), attributes: vec![("type".into(), "month".into())], ..Default::default() },
                Element { tag: "input".into(), id: "datetime-step".into(), parent: Some(0), value: "2024-03-01T12:20".into(), attributes: vec![("type".into(), "datetime-local".into()), ("min".into(), "2024-03-01T12:00".into()), ("max".into(), "2024-03-01T13:00".into()), ("step".into(), "900".into())], ..Default::default() },
                Element { tag: "input".into(), id: "week-step".into(), parent: Some(0), value: "2020-W02".into(), attributes: vec![("type".into(), "week".into()), ("min".into(), "2020-W01".into()), ("max".into(), "2020-W53".into()), ("step".into(), "2".into())], ..Default::default() },
                Element { tag: "input".into(), id: "week-53".into(), parent: Some(0), value: "2020-W53".into(), attributes: vec![("type".into(), "week".into()), ("min".into(), "2020-W01".into()), ("max".into(), "2020-W53".into())], ..Default::default() },
                Element { tag: "input".into(), id: "week-invalid".into(), parent: Some(0), value: "2021-W53".into(), attributes: vec![("type".into(), "week".into())], ..Default::default() },
                Element { tag: "input".into(), id: "pattern".into(), parent: Some(0), value: "abc".into(), attributes: vec![("type".into(), "text".into()), ("pattern".into(), "[A-Z]{3}".into())], ..Default::default() },
                Element { tag: "input".into(), id: "invalid-pattern".into(), parent: Some(0), value: "anything".into(), attributes: vec![("type".into(), "text".into()), ("pattern".into(), "[".into())], ..Default::default() },
                Element { tag: "input".into(), id: "email-spaces".into(), parent: Some(0), value: " \tme@example.org\r ".into(), attributes: vec![("type".into(), "email".into())], ..Default::default() },
                Element { tag: "input".into(), id: "email-ascii-blank".into(), parent: Some(0), value: " \t\r\n".into(), attributes: vec![("type".into(), "email".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const email = document.getElementById('email'), emails = document.getElementById('emails');
                const url = document.getElementById('url'), long = document.getElementById('long'), short = document.getElementById('short');
                const step = document.getElementById('step'), under = document.getElementById('under'), bad = document.getElementById('bad');
                const range = document.getElementById('required-range'), color = document.getElementById('required-color');
                const rangeClamp = document.getElementById('range-clamp'), rangeBad = document.getElementById('range-bad');
                const rangeDefault = document.getElementById('range-default'), rangeMidpoint = document.getElementById('range-midpoint');
                const dateStep = document.getElementById('date-step'), dateUnder = document.getElementById('date-under');
                const dateInvalid = document.getElementById('date-invalid');
                const timeStep = document.getElementById('time-step'), timeUnder = document.getElementById('time-under');
                const timeInvalid = document.getElementById('time-invalid');
                const monthStep = document.getElementById('month-step'), monthInvalid = document.getElementById('month-invalid');
                const datetimeStep = document.getElementById('datetime-step');
                const weekStep = document.getElementById('week-step'), week53 = document.getElementById('week-53');
                const weekInvalid = document.getElementById('week-invalid');
                const emailSpaces = document.getElementById('email-spaces'), emailBlank = document.getElementById('email-ascii-blank');
                const pattern = document.getElementById('pattern'), invalidPattern = document.getElementById('invalid-pattern');
                if (!email.validity.typeMismatch || !emails.validity.typeMismatch || !url.validity.typeMismatch) throw Error('type mismatch');
                if (!emailSpaces.validity.valid || !emailBlank.validity.valid) throw Error('email whitespace sanitization');
                emails.value = 'a@example.org, b@example.org';
                if (emails.validity.typeMismatch) throw Error('multiple emails');
                email.value = 'me@example.org'; url.value = 'https://example.org/path';
                if (!email.validity.valid || !url.validity.valid) throw Error('valid types');
                if (long.validity.tooLong || short.validity.tooShort) throw Error('script assigned length');
                if (!step.validity.stepMismatch || !under.validity.rangeUnderflow || !bad.validity.badInput) throw Error('numeric');
                if (!range.willValidate || range.validity.valueMissing || !color.willValidate || color.validity.valueMissing || color.value !== '#000000') throw Error('required is inapplicable to range and color');
                if (!rangeClamp.validity.valid || !rangeBad.validity.valid) throw Error('range value sanitization');
                if (rangeDefault.value !== '50' || rangeMidpoint.value !== '6') throw Error('range default midpoint');
                if (!dateStep.validity.stepMismatch || !dateUnder.validity.rangeUnderflow || !dateInvalid.validity.badInput) throw Error('date constraints');
                if (!timeStep.validity.stepMismatch || !timeUnder.validity.rangeUnderflow || !timeInvalid.validity.badInput) throw Error('time constraints');
                if (!monthStep.validity.stepMismatch || !monthInvalid.validity.badInput || !datetimeStep.validity.stepMismatch) throw Error('month and datetime constraints');
                if (!weekStep.validity.stepMismatch || !week53.validity.valid || !weekInvalid.validity.badInput) throw Error('week constraints');
                if (!pattern.validity.patternMismatch || !invalidPattern.validity.valid) throw Error('pattern');
                pattern.value = 'ABC'; if (!pattern.validity.valid) throw Error('pattern match');
                pattern.value = 'ABC\n'; if (!pattern.validity.patternMismatch) throw Error('pattern end anchor');
                document.title = 'constraints';
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("constraints"));
        for (index, value) in [(4, "abcde"), (5, "ab")] {
            let input = dom.event_with_values("input", vec![index], vec![(index, value.into())], vec![], None).unwrap();
            assert_eq!(input.errors, 0);
        }
        let long_validity = val(&dom.els[4], "validity", &mut dom.c).unwrap().as_object().unwrap();
        let short_validity = val(&dom.els[5], "validity", &mut dom.c).unwrap().as_object().unwrap();
        assert!(val(&long_validity, "tooLong", &mut dom.c).unwrap().to_boolean());
        assert!(val(&short_validity, "tooShort", &mut dom.c).unwrap().to_boolean());
    }
    #[test]
    fn canceled_radio_click_restores_group_and_preserves_other_changes() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "f".into(), ..Default::default() },
                Element { tag: "input".into(), id: "red".into(), parent: Some(0), checked: Some(true), attributes: vec![("type".into(), "radio".into()), ("name".into(), "color".into()), ("checked".into(), "".into())], ..Default::default() },
                Element { tag: "input".into(), id: "blue".into(), parent: Some(0), checked: Some(false), attributes: vec![("type".into(), "radio".into()), ("name".into(), "color".into())], ..Default::default() },
                Element { tag: "input".into(), id: "extra".into(), parent: Some(0), checked: Some(false), attributes: vec![("type".into(), "checkbox".into())], ..Default::default() },
                Element { tag: "input".into(), id: "alone".into(), parent: Some(0), checked: Some(false), attributes: vec![("type".into(), "radio".into()), ("name".into(), "other".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const blue = document.getElementById('blue'), alone = document.getElementById('alone');
                blue.onclick = e => { if (!blue.checked) throw Error('activation'); document.getElementById('extra').checked = true; e.preventDefault(); };
                blue.oninput = () => { throw Error('unexpected input'); };
                blue.onchange = () => { throw Error('unexpected change'); };
                alone.onclick = e => e.preventDefault();
            "#.into()],
        }).unwrap();
        let reply = dom.click_with_values(vec![2, 0], vec![], vec![(1, false), (2, true)]).unwrap();
        assert!(reply.default_prevented);
        assert_eq!(reply.errors, 0);
        assert!(reply.patches.iter().any(|p| p.index == 1 && p.checked == Some(true)));
        assert!(reply.patches.iter().any(|p| p.index == 2 && p.checked == Some(false)));
        assert!(reply.patches.iter().any(|p| p.index == 3 && p.checked == Some(true)));
        assert!(val(&dom.els[1], "checked", &mut dom.c).unwrap().to_boolean());
        assert!(!val(&dom.els[2], "checked", &mut dom.c).unwrap().to_boolean());
        let reply = dom.click_with_values(vec![4, 0], vec![], vec![(4, true)]).unwrap();
        assert!(reply.default_prevented);
        assert!(reply.patches.iter().any(|p| p.index == 4 && p.checked == Some(false)));
    }
    #[test]
    fn checked_state_reaches_click_handler_and_script_changes_are_reported() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "input".into(), id: "box".into(), checked: Some(false), value: "on".into(), ..Default::default() }],
            scripts: vec![r#"
                const box = document.getElementById('box');
                box.addEventListener('click', () => {
                    if (!box.checked || box.value !== 'on') throw Error('checked input');
                    box.checked = false; document.title = 'handled';
                });
            "#.into()],
        }).unwrap();
        let reply = dom.event_with_values("click", vec![0], vec![], vec![(0, true)], None).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("handled"));
        assert_eq!(reply.patches[0].checked, Some(false));
    }
    #[test]
    fn checkbox_activation_dispatches_events_in_order_unless_canceled() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "input".into(), id: "box".into(), checked: Some(false), attributes: vec![("type".into(), "checkbox".into())], ..Default::default() }],
            scripts: vec![r#"
                const box = document.getElementById('box');
                let events = [];
                box.onclick = event => { events.push('click'); if (!box.checked) event.preventDefault(); };
                box.oninput = event => { if (!event.bubbles || event.cancelable) throw Error('input'); events.push('input'); };
                box.onchange = event => { if (!event.bubbles || event.cancelable) throw Error('change'); events.push('change'); document.title = events.join(','); };
            "#.into()],
        }).unwrap();
        let reply = dom.click_with_values(vec![0], vec![], vec![(0, true)]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("click,input,change"));
        let reply = dom.click_with_values(vec![0], vec![], vec![(0, false)]).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.default_prevented);
        assert!(reply.title.is_none());
        assert!(reply.patches.iter().any(|patch| patch.index == 0 && patch.checked == Some(true)));
        assert!(val(&dom.els[0], "checked", &mut dom.c).unwrap().to_boolean());
    }
    #[test]
    fn default_checked_does_not_overwrite_dirty_checked_state() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "input".into(), id: "clean".into(), checked: Some(false), ..Default::default() },
                Element { tag: "input".into(), id: "dirty".into(), checked: Some(true), attributes: vec![("checked".into(), "".into())], ..Default::default() },
            ],
            scripts: vec![r#"
                const clean = document.getElementById('clean'), dirty = document.getElementById('dirty');
                if (clean.checked || clean.defaultChecked || !dirty.checked || !dirty.defaultChecked) throw Error('initial');
                clean.defaultChecked = true;
                if (!clean.checked || !clean.hasAttribute('checked')) throw Error('clean follows default');
                clean.checked = false;
                clean.defaultChecked = false;
                clean.defaultChecked = true;
                if (clean.checked || !clean.defaultChecked) throw Error('dirty clean');
                dirty.checked = true;
                dirty.defaultChecked = false;
                if (!dirty.checked || dirty.defaultChecked || dirty.hasAttribute('checked')) throw Error('dirty removal');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.patches.iter().any(|patch| patch.index == 0 && patch.attributes.contains(&("checked".into(), Some("".into())))));
        assert!(reply.patches.iter().any(|patch| patch.index == 1 && patch.attributes.contains(&("checked".into(), None))));
    }
    #[test]
    fn user_checked_change_marks_state_dirty() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "input".into(), id: "box".into(), checked: Some(false), ..Default::default() }],
            scripts: vec![r#"
                const box = document.getElementById('box');
                box.addEventListener('click', () => {
                    box.defaultChecked = true; box.defaultChecked = false;
                    if (!box.checked || box.defaultChecked) throw Error('user state lost');
                    document.title = 'ok';
                });
            "#.into()],
        }).unwrap();
        let reply = dom.event_with_values("click", vec![0], vec![], vec![(0, true)], None).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("ok"));
    }

    #[test]
    fn get_elements_by_class_name_matches_all_requested_tokens() {
        let (_, reply) = run(r#"
            const button = document.getElementById('btn');
            button.className = 'blue active';
            if (document.getElementsByClassName(' active  blue ').length !== 1)
                throw Error('multiple classes');
            if (document.getElementsByClassName('blue missing').length !== 0 ||
                document.getElementsByClassName('  ').length !== 0)
                throw Error('unexpected match');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn compound_selectors_and_lists_follow_document_order() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "button".into(), id: "first".into(), class: "blue active café".into(), ..Default::default() },
                Element { tag: "div".into(), id: "second".into(), class: "blue".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const first = document.getElementById('first'), second = document.getElementById('second');
                if (document.querySelector('BUTTON.blue.active#first') !== first) throw Error('compound');
                if (document.querySelector('.café') !== first) throw Error('unicode');
                if (document.querySelector('div, button') !== first) throw Error('order');
                const matches = document.querySelectorAll('.blue, #first');
                if (matches.length !== 2 || matches[0] !== first || matches[1] !== second) throw Error('list');
                first.className = 'active';
                if (document.querySelector('button.blue.active') !== null) throw Error('mutation');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn selectors_match_descendants_and_direct_children() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "section".into(), id: "root".into(), ..Default::default() },
                Element { tag: "div".into(), parent: Some(0), ..Default::default() },
                Element { tag: "div".into(), parent: Some(1), ..Default::default() },
                Element { tag: "button".into(), id: "target".into(), parent: Some(2), ..Default::default() },
                Element { tag: "button".into(), id: "other".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const target = document.getElementById('target');
                if (target.parentElement.tagName !== 'DIV' || target.parentNode !== target.parentElement ||
                    target.parentElement.parentElement.parentElement.id !== 'root') throw Error('parent');
                if (document.getElementById('root').parentElement !== null) throw Error('root parent');
                if (document.querySelector('section > div button') !== target) throw Error('ancestor backtracking');
                if (document.querySelector('section > button') !== null) throw Error('direct child');
                if (document.querySelector('#root div > button') !== target) throw Error('mixed');
                if (document.querySelectorAll('section button, #target').length !== 1) throw Error('duplicates');
                if (!target.matches('#root div > button, .missing') || target.matches('section > button')) throw Error('matches');
                if (target.closest('button, section') !== target || target.closest('section') !== document.getElementById('root')) throw Error('closest');
                target.parentElement.className = 'active';
                if (target.closest('div.active') !== target.parentElement || target.closest('.missing') !== null) throw Error('closest mutation');
                const root = document.getElementById('root');
                if (root.querySelector('section button') !== target || root.querySelector('#root') !== null ||
                    root.querySelector('#other') !== null) throw Error('scope');
                if (root.querySelectorAll('button, div').length !== 3 ||
                    root.getElementsByTagName('button').length !== 1 ||
                    root.getElementsByClassName('active').length !== 1) throw Error('scoped collections');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn live_collections_follow_attribute_changes_but_query_selector_all_is_static() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "section".into(), id: "root".into(), ..Default::default() },
                Element { tag: "input".into(), id: "first".into(), class: "chosen".into(), parent: Some(0), attributes: vec![("name".into(), "q".into())], ..Default::default() },
                Element { tag: "input".into(), id: "second".into(), parent: Some(0), ..Default::default() },
                Element { tag: "input".into(), id: "outside".into(), class: "chosen".into(), ..Default::default() },
            ],
            scripts: vec![r#"
                const root = document.getElementById('root'), first = document.getElementById('first'), second = document.getElementById('second');
                const classes = root.getElementsByClassName('chosen'), names = document.getElementsByName('q');
                const inputs = root.getElementsByTagName('input'), fixed = root.querySelectorAll('.chosen');
                if (classes.length !== 1 || classes[0] !== first || classes.first !== first || names.item(0) !== first || inputs.namedItem('second') !== second) throw Error('initial');
                first.className = ''; second.className = 'chosen'; first.name = 'other'; second.name = 'q'; second.id = 'renamed';
                if (classes.length !== 1 || classes[0] !== second || classes.renamed !== second || classes.first !== undefined ||
                    names.length !== 1 || names[0] !== second || inputs.namedItem('renamed') !== second || inputs.namedItem('second') !== null) throw Error('live');
                if (fixed.length !== 1 || fixed[0] !== first || [...classes][0] !== second || [...names.values()][0] !== second) throw Error('snapshot');
                let seen = ''; names.forEach((e, i, list) => { if (i !== 0 || list !== names) throw Error('callback'); seen = e.id; });
                if (seen !== 'renamed') throw Error('foreach');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn sibling_selectors_distinguish_adjacent_and_earlier_elements() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "section".into(), id: "root".into(), ..Default::default() },
                Element { tag: "div".into(), id: "a".into(), parent: Some(0), ..Default::default() },
                Element { tag: "div".into(), id: "b".into(), parent: Some(0), previous: Some(1), adjacent: true, ..Default::default() },
                Element { tag: "button".into(), id: "c".into(), parent: Some(0), previous: Some(2), adjacent: false, ..Default::default() },
            ],
            scripts: vec![r#"
                const b = document.getElementById('b'), c = document.getElementById('c');
                if (document.querySelector('#a + #b') !== b || !b.matches('section > #a + div')) throw Error('adjacent');
                if (document.querySelector('#b + #c') !== null) throw Error('omitted sibling');
                if (document.querySelector('#a ~ #c') !== c || !c.matches('#a + #b ~ button')) throw Error('general sibling');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn class_names_use_html_whitespace() {
        let (_, reply) = run(r#"
            const b = document.getElementById('btn');
            b.className = 'one\u000btwo';
            if (document.getElementsByClassName('one').length !== 0) throw Error('vertical tab');
            b.className = 'one\ftwo';
            if (document.getElementsByClassName('one two').length !== 1) throw Error('form feed');
        "#);
        assert_eq!(reply.errors, 0);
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
    fn synthetic_events_capture_bubble_cancel_and_reuse() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "section".into(), id: "root".into(), ..Default::default() },
                Element { tag: "button".into(), id: "target".into(), parent: Some(0), ..Default::default() },
            ],
            scripts: vec![r#"
                const root = document.getElementById('root'), target = document.getElementById('target');
                const order = [], detail = {answer: 42};
                window.addEventListener('custom', e => order.push('window-capture:' + e.eventPhase), true);
                document.addEventListener('custom', e => order.push('document-capture:' + e.eventPhase), true);
                root.addEventListener('custom', e => order.push('root-capture:' + e.eventPhase), true);
                target.addEventListener('custom', e => { if (e.target !== target || e.detail !== detail || e.isTrusted) throw Error('event'); order.push('target:' + e.eventPhase); e.preventDefault(); });
                root.addEventListener('custom', e => order.push('root-bubble:' + e.eventPhase));
                document.addEventListener('custom', e => order.push('document-bubble:' + e.eventPhase));
                window.addEventListener('custom', e => order.push('window-bubble:' + e.eventPhase));
                const e = new CustomEvent('custom', {bubbles: true, cancelable: true, detail});
                if (!(e instanceof Event) || !(e instanceof CustomEvent) || Object.prototype.toString.call(e) !== '[object CustomEvent]' || e.target !== null || e.defaultPrevented || e.isTrusted) throw Error('construction');
                if (target.dispatchEvent(e) !== false || !e.defaultPrevented || e.currentTarget !== null || e.eventPhase !== Event.NONE || e.target !== target) throw Error('dispatch');
                if (order.join(',') !== 'window-capture:1,document-capture:1,root-capture:1,target:2,root-bubble:3,document-bubble:3,window-bubble:3') throw Error('order');
                let count = 0, bubbled = 0; const stop = event => { count++; event.stopPropagation(); };
                target.addEventListener('again', stop); root.addEventListener('again', () => { bubbled++; });
                const again = new Event('again', {bubbles: true});
                if (!target.dispatchEvent(again) || !target.dispatchEvent(again) || count !== 2 || bubbled !== 0) throw Error('reuse');
                let nested = false; target.addEventListener('nested', event => { try { target.dispatchEvent(event); } catch (error) { nested = error instanceof DOMException && error.name === 'InvalidStateError'; } });
                target.dispatchEvent(new Event('nested')); if (!nested) throw Error('nested');
                let invalid = false; try { target.dispatchEvent(new Event('')); } catch (error) { invalid = error instanceof DOMException && error.name === 'InvalidStateError'; }
                if (!invalid) throw Error('invalid event state');
                let checked = 0; target.addEventListener('checked', () => checked++); target.dispatchEvent(new Event('checked'));
                if (checked !== 1) throw Error('custom listener name');
                let documentEvents = 0, windowEvents = 0;
                document.addEventListener('document-test', () => documentEvents++);
                window.addEventListener('window-test', () => windowEvents++);
                if (!document.dispatchEvent(new Event('document-test')) || !window.dispatchEvent(new Event('window-test')) || documentEvents !== 1 || windowEvents !== 1) throw Error('root dispatch');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn native_event_cannot_be_redispatched_until_dispatch_completes() {
        let (mut dom, first) = run(r#"
            const button = document.getElementById('btn');
            let blocked = false, replayed = 0, saved, nativePrototype = false;
            button.addEventListener('click', e => {
                if (!e.isTrusted) { replayed++; return; }
                nativePrototype = e instanceof Event && Object.prototype.toString.call(e) === '[object Event]';
                saved = e;
                try { button.dispatchEvent(e); } catch { blocked = true; }
            });
        "#);
        assert_eq!(first.errors, 0);
        let click = dom.click(vec![0]).unwrap();
        assert_eq!(click.errors, 0);
        dom.c.eval(Source::from_bytes(r#"
            if (!nativePrototype || !blocked || !saved.isTrusted || !button.dispatchEvent(saved) || saved.isTrusted || replayed !== 1) throw Error('redispatch');
        "#)).unwrap();
    }
    #[test]
    fn event_target_and_abort_signal_remove_listeners() {
        let (_, reply) = run(r#"
            const target = new EventTarget(), controller = new AbortController(), signal = controller.signal;
            if (!(target instanceof EventTarget) || !(signal instanceof AbortSignal) || !(signal instanceof EventTarget) ||
                !(document instanceof EventTarget) || !(document.getElementById('btn') instanceof EventTarget) ||
                signal !== controller.signal || signal.aborted || signal.reason !== undefined) throw Error('initial');
            let borrowed = 0; const listener = () => borrowed++;
            EventTarget.prototype.addEventListener.call(target, 'borrowed', listener);
            EventTarget.prototype.dispatchEvent.call(target, new Event('borrowed'));
            EventTarget.prototype.removeEventListener.call(target, 'borrowed', listener);
            target.dispatchEvent(new Event('borrowed'));
            if (borrowed !== 1) throw Error('prototype');
            let called = 0, after = 0, aborted = 0, trusted = false;
            const reason = {why: 'done'};
            signal.onabort = event => { aborted++; trusted = event.isTrusted && event.target === signal && signal.aborted; };
            target.addEventListener('work', () => { called++; controller.abort(reason); });
            target.addEventListener('work', () => { after++; }, {signal});
            if (!target.dispatchEvent(new Event('work')) || called !== 1 || after !== 0 || aborted !== 1 || !trusted ||
                !signal.aborted || signal.reason !== reason) throw Error('abort');
            controller.abort('ignored');
            target.addEventListener('work', () => { after++; }, {signal});
            target.dispatchEvent(new Event('work'));
            if (called !== 2 || after !== 0 || aborted !== 1) throw Error('repeat');
            let caught; try { signal.throwIfAborted(); } catch (e) { caught = e; }
            if (caught !== reason) throw Error('reason');
            const pre = AbortSignal.abort('early');
            if (!pre.aborted || pre.reason !== 'early') throw Error('static');
            const defaultAbort = AbortSignal.abort();
            if (!defaultAbort.aborted || !(defaultAbort.reason instanceof DOMException) || defaultAbort.reason.name !== 'AbortError' || defaultAbort.reason.code !== 20) throw Error('default reason');
            let threw = false; try { new AbortSignal(); } catch { threw = true; }
            if (!threw) throw Error('constructor');
            threw = false; try { target.addEventListener('x', () => {}, {signal: {}}); } catch { threw = true; }
            if (!threw) throw Error('signal type');
            threw = false; try { EventTarget.prototype.addEventListener.call({}, 'x', () => {}); } catch { threw = true; }
            if (!threw) throw Error('receiver');
            const duringOptions = new AbortController(); let late = 0;
            target.addEventListener('late', () => late++, {get capture() { duringOptions.abort(); return false; }, signal: duringOptions.signal});
            target.dispatchEvent(new Event('late'));
            if (late !== 0) throw Error('abort during options');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn dom_exception_exposes_legacy_codes_and_error_identity() {
        let (_, reply) = run(r#"
            const e = new DOMException('failed', 'AbortError');
            if (!(e instanceof Error) || !(e instanceof DOMException) || e.name !== 'AbortError' || e.message !== 'failed' ||
                e.code !== 20 || String(e) !== 'AbortError: failed' || Object.prototype.toString.call(e) !== '[object DOMException]' ||
                DOMException.ABORT_ERR !== 20 || e.ABORT_ERR !== 20) throw Error('exception');
            if (new DOMException('', 'TimeoutError').code !== 23 || new DOMException('', 'NoDataAllowedError').code !== 0 ||
                new DOMException().name !== 'Error') throw Error('codes');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn abort_signal_any_propagates_reason_and_dependent_state() {
        let (_, reply) = run(r#"
            const a = new AbortController(), b = new AbortController(), reason = {kind: 'first'};
            const combined = AbortSignal.any([a.signal, b.signal, a.signal]);
            const nested = AbortSignal.any([combined]);
            let order = [], calls = 0; const target = new EventTarget();
            target.addEventListener('work', () => calls++, {signal: combined});
            a.signal.addEventListener('abort', () => order.push('a:' + combined.aborted + ':' + nested.aborted));
            combined.addEventListener('abort', () => order.push('combined:' + nested.aborted));
            nested.addEventListener('abort', () => order.push('nested'));
            a.abort(reason);
            target.dispatchEvent(new Event('work'));
            if (order.join(',') !== 'a:true:true,combined:true,nested' || calls !== 0 ||
                combined.reason !== reason || nested.reason !== reason) throw Error('propagation');
            b.abort('later'); if (combined.reason !== reason || nested.reason !== reason) throw Error('reason');
            const pre = AbortSignal.any([AbortSignal.abort('one'), AbortSignal.abort('two')]);
            if (!pre.aborted || pre.reason !== 'one' || AbortSignal.any([]).aborted) throw Error('initial');
            let threw = false; try { AbortSignal.any([pre, {}]); } catch { threw = true; }
            if (!threw) throw Error('invalid source');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn event_listener_registration_and_removal() {
        let (mut dom, reply) = run(r#"
            const button = document.getElementById('btn');
            let count = 0;
            function handler() { button.textContent = String(++count); }
            button.addEventListener('click', handler);
            button.addEventListener('click', handler);
            button.addEventListener('click', () => button.removeEventListener('click', handler));
        "#);
        assert_eq!(reply.errors, 0);
        let first = dom.click(vec![0]).unwrap();
        assert_eq!(first.patches[0].text.as_deref(), Some("1"));
        let second = dom.click(vec![0]).unwrap();
        assert!(second.patches.is_empty());
    }
    #[test]
    fn event_handler_properties_preserve_registration_order() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn'); let trace = [];
            const first = () => trace.push('first');
            const attribute = () => trace.push('attribute');
            b.addEventListener('click', first);
            b.onclick = () => trace.push('old');
            b.addEventListener('click', () => { trace.push('last'); document.title = trace.join(','); });
            b.onclick = attribute;
            b.removeEventListener('click', attribute);
            if (b.onclick !== attribute) throw Error('getter');
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("first,attribute,last"));
    }
    #[test]
    fn event_handler_property_readdition_gets_new_position() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn'); let trace = [];
            b.onclick = () => trace.push('old');
            b.addEventListener('click', () => trace.push('listener'));
            b.onclick = null;
            if (b.onclick !== null) throw Error('not removed');
            b.onclick = () => { trace.push('new'); document.title = trace.join(','); };
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("listener,new"));
    }
    #[test]
    fn event_listener_objects_use_handle_event_and_identity() {
        let (mut dom, _) = run(r#"
            const button = document.getElementById('btn');
            const listener = { count: 0, handleEvent(e) {
                if (this !== listener || e.target !== button) throw Error('listener receiver');
                document.title = String(++this.count);
            }};
            button.addEventListener('click', listener);
            button.addEventListener('click', listener);
            button.addEventListener('click', () => button.removeEventListener('click', listener), {once:true});
        "#);
        let first = dom.click(vec![0]).unwrap();
        assert_eq!(first.errors, 0);
        assert_eq!(first.title.as_deref(), Some("1"));
        let second = dom.click(vec![0]).unwrap();
        assert_eq!(second.errors, 0);
        assert!(second.title.is_none());
    }
    #[test]
    fn failing_listener_object_does_not_stop_other_listeners() {
        let (mut dom, _) = run(r#"
            const button = document.getElementById('btn');
            button.addEventListener('click', {get handleEvent() { throw Error('getter'); }});
            button.addEventListener('click', () => { document.title = 'continued'; });
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 1);
        assert_eq!(reply.title.as_deref(), Some("continued"));
    }
    #[test]
    fn event_once_and_removal_during_dispatch() {
        let (mut dom, reply) = run(r#"
            const button = document.getElementById('btn');
            let count = 0;
            function skipped() { count += 100; }
            button.addEventListener('click', () => {
                button.removeEventListener('click', skipped);
                button.textContent = String(++count);
            }, { once: true });
            button.addEventListener('click', skipped);
            button.addEventListener('click', () => {
                button.textContent = String(count += 10);
            });
        "#);
        assert_eq!(reply.errors, 0);
        let first = dom.click(vec![0]).unwrap();
        assert_eq!(first.patches[0].text.as_deref(), Some("11"));
        let second = dom.click(vec![0]).unwrap();
        assert_eq!(second.patches[0].text.as_deref(), Some("21"));
    }
    #[test]
    fn event_errors_do_not_stop_other_listeners() {
        let (mut dom, reply) = run(r#"
            const button = document.getElementById('btn');
            button.addEventListener('click', () => { throw Error('listener'); });
            button.addEventListener('click', () => { button.textContent = 'continued'; });
        "#);
        assert_eq!(reply.errors, 0);
        let clicked = dom.click(vec![0]).unwrap();
        assert_eq!(clicked.errors, 1);
        assert_eq!(clicked.patches[0].text.as_deref(), Some("continued"));
    }
    #[test]
    fn prevent_default_respects_passive_and_cancelable() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn');
            b.addEventListener('click', e => {
                e.preventDefault();
                if (e.defaultPrevented) throw Error('passive');
            }, {passive:true});
            b.addEventListener('click', e => { e.preventDefault(); if (!e.defaultPrevented) throw Error('prevent'); });
            b.addEventListener('input', e => { e.preventDefault(); if (e.defaultPrevented || e.cancelable) throw Error('noncancelable'); });
        "#);
        let click = dom.click(vec![0]).unwrap();
        assert_eq!(click.errors, 0);
        assert!(click.default_prevented);
        let input = dom.event("input", vec![0]).unwrap();
        assert_eq!(input.errors, 0);
        assert!(!input.default_prevented);
    }
    #[test]
    fn submit_event_bubbles_with_submitter_and_can_be_canceled() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![
                Element { tag: "form".into(), id: "form".into(), ..Default::default() },
                Element { tag: "button".into(), id: "send".into(), parent: Some(0), ..Default::default() },
            ],
            scripts: vec![r#"
                const form = document.getElementById('form'), button = document.getElementById('send');
                form.addEventListener('submit', e => {
                    if (e.target !== form || e.submitter !== button || !e.cancelable || !e.bubbles) throw Error('submit');
                    e.preventDefault();
                });
                document.addEventListener('submit', e => { if (!e.defaultPrevented) throw Error('bubble'); document.title = 'submitted'; });
            "#.into()],
        }).unwrap();
        let reply = dom.event_with_values("submit", vec![0], vec![], vec![], Some(1)).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.default_prevented);
        assert_eq!(reply.title.as_deref(), Some("submitted"));
    }
    #[test]
    fn only_event_handler_property_returning_false_prevents_default() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn');
            b.addEventListener('click', () => false);
            b.onclick = () => false;
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 0);
        assert!(reply.default_prevented);
        let (mut dom, _) = run("document.getElementById('btn').addEventListener('click', () => false);");
        assert!(!dom.click(vec![0]).unwrap().default_prevented);
    }
    #[test]
    fn event_bubbles_to_window_with_same_event_object() {
        let (mut dom, reply) = run(r#"
            const button = document.getElementById('btn');
            let first;
            button.addEventListener('click', e => { first = e; document.title = 'button'; });
            document.addEventListener('click', e => {
                if (e !== first || e.target !== button || e.currentTarget !== document) throw Error('document');
                document.title += ',document';
            });
            window.addEventListener('click', e => {
                if (e !== first || e.currentTarget !== window) throw Error('window');
                document.title += ',window';
            });
        "#);
        assert_eq!(reply.errors, 0);
        let clicked = dom.click(vec![0]).unwrap();
        assert_eq!(clicked.errors, 0);
        assert_eq!(clicked.title.as_deref(), Some("button,document,window"));
    }
    #[test]
    fn capture_and_bubble_order_and_phase() {
        let (mut dom, _) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), modules: vec![],
            elements: vec![Element { tag: "button".into(), id: "btn".into(), ..Default::default() },
                Element { tag: "div".into(), id: "parent".into(), ..Default::default() }],
            scripts: vec![r#"
                const b = document.getElementById('btn'), p = document.getElementById('parent');
                let trace = [];
                function add(label, phase) { return e => { if(e.eventPhase !== phase) throw Error('phase'); trace.push(label); document.title = trace.join(','); }; }
                window.addEventListener('click', add('window-c', 1), true);
                document.addEventListener('click', add('doc-c', 1), {capture:true});
                p.addEventListener('click', add('parent-c', 1), true);
                b.addEventListener('click', add('target-c', 2), true);
                b.addEventListener('click', add('target-b', 2));
                p.addEventListener('click', add('parent-b', 3));
                document.addEventListener('click', add('doc-b', 3));
                window.addEventListener('click', add('window-b', 3));
            "#.into()],
        }).unwrap();
        let reply = dom.click(vec![0, 1]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("window-c,doc-c,parent-c,target-c,target-b,parent-b,doc-b,window-b"));
    }
    #[test]
    fn capture_registration_and_removal_are_distinct() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn'); let n = 0;
            function listener() { document.title = String(++n); }
            b.addEventListener('click', listener, true);
            b.addEventListener('click', listener, false);
            b.removeEventListener('click', listener, true);
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("1"));
    }
    #[test]
    fn stop_propagation_at_target_capture_keeps_target_bubble() {
        let (mut dom, _) = run(r#"
            const b = document.getElementById('btn');
            b.addEventListener('click', e => { e.stopPropagation(); document.title = 'capture'; }, true);
            b.addEventListener('click', () => { document.title += ',bubble'; });
            document.addEventListener('click', () => { document.title += ',document'; });
        "#);
        let reply = dom.click(vec![0]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("capture,bubble"));
    }
    #[test]
    fn stopping_propagation_respects_other_listeners_on_target() {
        let (mut dom, _) = run(r#"
            const button = document.getElementById('btn');
            button.addEventListener('click', e => { e.stopPropagation(); document.title = 'first'; });
            button.addEventListener('click', () => { document.title += ',second'; });
            document.addEventListener('click', () => { document.title += ',document'; });
        "#);
        let clicked = dom.click(vec![0]).unwrap();
        assert_eq!(clicked.errors, 0);
        assert_eq!(clicked.title.as_deref(), Some("first,second"));
    }
    #[test]
    fn stopping_immediate_propagation_skips_other_listeners() {
        let (mut dom, _) = run(r#"
            const button = document.getElementById('btn');
            button.addEventListener('click', e => { e.stopImmediatePropagation(); document.title = 'first'; });
            button.addEventListener('click', () => { document.title += ',second'; });
            window.addEventListener('click', () => { document.title += ',window'; });
        "#);
        let clicked = dom.click(vec![0]).unwrap();
        assert_eq!(clicked.errors, 0);
        assert_eq!(clicked.title.as_deref(), Some("first"));
    }
    #[test]
    fn listener_added_during_dispatch_waits_for_next_event() {
        let (mut dom, reply) = run(r#"
            const button = document.getElementById('btn');
            button.onclick = () => button.addEventListener('click', () => {
                button.textContent = 'later';
            }, { once: true });
        "#);
        assert_eq!(reply.errors, 0);
        assert!(dom.click(vec![0]).unwrap().patches.is_empty());
        assert_eq!(dom.click(vec![0]).unwrap().patches[0].text.as_deref(), Some("later"));
    }
    #[test]
    fn dom_ready() {
        let (_,r)=run("document.addEventListener('DOMContentLoaded',()=>{document.querySelector('.blue').style.color='#abcdef';document.title='OK';});");
        assert_eq!(r.title.as_deref(), Some("OK"));
        assert_eq!(r.patches[0].color.as_deref(), Some("#abcdef"))
    }
    #[test]
    fn ready_state_events_follow_loading_order() {
        let (_, reply) = Dom::start(PageData {
            title: "T".into(), url: "https://example.org/".into(), elements: vec![],
            scripts: vec![r#"
                window.trace = ['classic:' + document.readyState];
                window.addEventListener('readystatechange', e => {
                    if (e.bubbles || e.eventPhase !== 1 || e.target !== document) throw Error('capture');
                    trace.push('window:' + document.readyState);
                }, true);
                window.addEventListener('readystatechange', () => { throw Error('must not bubble'); });
                document.onreadystatechange = e => {
                    if (e.eventPhase !== 2) throw Error('target');
                    trace.push('state:' + document.readyState);
                };
                document.addEventListener('DOMContentLoaded', () => {
                    trace.push('dom:' + document.readyState);
                    Promise.resolve().then(() => trace.push('microtask'));
                });
                window.addEventListener('load', () => { trace.push('load:' + document.readyState); document.title = trace.join(','); });
            "#.into()],
            modules: vec![(None, "window.trace.push('module:' + document.readyState);".into())],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("classic:loading,window:interactive,state:interactive,module:interactive,dom:interactive,microtask,window:complete,state:complete,load:complete"));
    }
    #[test]
    fn dom_ready_captures_and_bubbles_through_window() {
        let (_, reply) = run(r#"
            let order = [], event;
            window.addEventListener('DOMContentLoaded', e => {
                if (e.eventPhase !== 1 || e.target !== document || !e.bubbles || document.readyState !== 'interactive') throw Error('capture');
                event = e; order.push('capture');
            }, true);
            document.addEventListener('DOMContentLoaded', e => {
                if (e !== event || e.eventPhase !== 2) throw Error('target');
                order.push('target');
            });
            window.addEventListener('DOMContentLoaded', e => {
                if (e !== event || e.eventPhase !== 3) throw Error('bubble');
                order.push('bubble');
            });
            window.addEventListener('load', () => {
                if (document.readyState !== 'complete' || event.currentTarget !== null || event.eventPhase !== 0) throw Error('load');
                document.title = order.join(',');
            });
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("capture,target,bubble"));
    }
    #[test]
    fn dom_ready_stop_on_window_capture_prevents_document_dispatch() {
        let (_, reply) = run(r#"
            window.addEventListener('DOMContentLoaded', e => e.stopPropagation(), true);
            document.addEventListener('DOMContentLoaded', () => { document.title = 'unexpected'; });
            window.addEventListener('load', () => { document.title = 'loaded'; });
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("loaded"));
    }
    #[test]
    fn promises() {
        let (_, r) = run(
            "Promise.resolve(42).then(x=>document.querySelectorAll('button')[0].textContent=x)",
        );
        assert_eq!(r.patches[0].text.as_deref(), Some("42"))
    }
    #[test]
    fn timers_run_callbacks_cancel_and_flush_promises() {
        let (mut dom, first) = run(r#"
            const cancelled = setTimeout(() => { document.title = 'wrong'; }, 5);
            clearTimeout(cancelled);
            setTimeout(function (value) {
                if (this !== window || value !== 'ready' || document.readyState !== 'complete') throw Error('timer');
                Promise.resolve().then(() => { document.title = value; });
            }, 5, 'ready');
        "#);
        assert_eq!(first.errors, 0);
        assert!(first.timer_delay_ms.is_some());
        std::thread::sleep(std::time::Duration::from_millis(20));
        let reply = dom.timer_tick(vec![], vec![]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("ready"));
        assert_eq!(reply.timer_delay_ms, None);
    }
    #[test]
    fn animation_frames_batch_cancel_and_defer_nested_requests() {
        let (mut dom, first) = run(r#"
            const cancelled = requestAnimationFrame(() => { document.title = 'cancelled'; });
            cancelAnimationFrame(cancelled);
            let timestamp;
            requestAnimationFrame(value => {
                timestamp = value;
                if (this !== window || typeof value !== 'number') throw Error('frame arguments');
                document.title = 'first';
                requestAnimationFrame(next => {
                    if (next < timestamp) throw Error('frame timestamp');
                    document.title += ',next';
                });
            });
            requestAnimationFrame(value => {
                if (value !== timestamp) throw Error('shared timestamp');
                throw Error('isolated frame exception');
            });
        "#);
        assert_eq!(first.errors, 0);
        assert!(first.timer_delay_ms.is_some());
        std::thread::sleep(std::time::Duration::from_millis(25));
        let frame = dom.timer_tick(vec![], vec![]).unwrap();
        assert_eq!(frame.errors, 1);
        assert_eq!(frame.title.as_deref(), Some("first"));
        assert!(frame.timer_delay_ms.is_some());
        std::thread::sleep(std::time::Duration::from_millis(25));
        let next = dom.timer_tick(vec![], vec![]).unwrap();
        assert_eq!(next.errors, 0);
        assert_eq!(next.title.as_deref(), Some("first,next"));
        assert_eq!(next.timer_delay_ms, None);
    }
    #[test]
    fn performance_now_is_monotonic_relative_to_time_origin() {
        let (_, reply) = run(r#"
            const first = performance.now();
            const second = performance.now();
            if (!Number.isFinite(first) || second < first || performance.timeOrigin < 1e12)
                throw Error('performance clock');
            document.title = 'performance';
        "#);
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("performance"));
    }
    #[test]
    fn text_encoding_handles_utf8_labels_views_and_fatal_errors() {
        let (_, reply) = run(r#"
            const encoder = new TextEncoder();
            const bytes = encoder.encode('A✓💩');
            if (encoder.encoding !== 'utf-8' || [...bytes].join(',') !== '65,226,156,147,240,159,146,169')
                throw Error('encode');
            if ([...encoder.encode('\uD800')].join(',') !== '239,191,189') throw Error('surrogate');
            const destination = new Uint8Array(4);
            const result = encoder.encodeInto('A✓💩', destination);
            if (result.read !== 2 || result.written !== 4 || [...destination].join(',') !== '65,226,156,147')
                throw Error('encodeInto');
            const defaults = new Uint8Array(9);
            if (encoder.encodeInto(undefined, defaults).read !== 9 || new TextDecoder().decode(defaults) !== 'undefined')
                throw Error('encodeInto conversion');
            const decoder = new TextDecoder();
            if (decoder.encoding !== 'utf-8' || decoder.decode(bytes) !== 'A✓💩') throw Error('decode');
            if (new TextDecoder('windows-1252').decode(new Uint8Array([0x80])) !== '€') throw Error('label');
            if (new TextDecoder('iso-8859-1').encoding !== 'windows-1252' ||
                new TextDecoder('utf-16le').decode(new Uint8Array([65, 0])) !== 'A' ||
                new TextDecoder('utf-16be').decode(new Uint8Array([0, 65])) !== 'A') throw Error('encoding labels');
            const view = new Uint8Array([0, 65, 66]).subarray(1);
            if (decoder.decode(view) !== 'AB') throw Error('view offset');
            if (new TextDecoder().decode(new Uint8Array([0xef, 0xbb, 0xbf, 65])) !== 'A' ||
                new TextDecoder('utf-8', {ignoreBOM: true}).decode(new Uint8Array([0xef, 0xbb, 0xbf, 65])) !== '\uFEFFA')
                throw Error('BOM');
            let threw = false;
            try { new TextDecoder('utf-8', {fatal: true}).decode(new Uint8Array([0xff])); } catch { threw = true; }
            if (!threw) throw Error('fatal');
            threw = false; try { new TextDecoder().decode([65]); } catch { threw = true; }
            if (!threw) throw Error('BufferSource');
            threw = false; try { new TextDecoder('replacement'); } catch { threw = true; }
            if (!threw) throw Error('replacement encoding');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn queue_microtask_interleaves_with_promises_and_reports_errors() {
        let (_, reply) = run(r#"
            const order = ['sync'];
            queueMicrotask(() => { order.push('first'); queueMicrotask(() => order.push('nested')); });
            Promise.resolve().then(() => order.push('promise'));
            queueMicrotask(() => { throw Error('microtask failure'); });
            queueMicrotask(() => order.push('last'));
            queueMicrotask(() => queueMicrotask(() => { document.title = order.join(','); }));
            let threw = false; try { queueMicrotask(null); } catch { threw = true; }
            if (!threw) throw Error('invalid callback');
        "#);
        assert_eq!(reply.errors, 1);
        assert_eq!(reply.title.as_deref(), Some("sync,first,promise,last,nested"));
    }
    #[test]
    fn abort_signal_timeout_dispatches_after_timer() {
        let (mut dom, first) = run(r#"
            const signal = AbortSignal.timeout(5);
            if (signal.aborted) throw Error('early');
            signal.onabort = event => { document.title = signal.reason.name + ':' + event.isTrusted; };
            let threw = false; try { AbortSignal.timeout(-1); } catch { threw = true; }
            if (!threw) throw Error('invalid');
        "#);
        assert_eq!(first.errors, 0);
        assert!(first.timer_delay_ms.is_some());
        std::thread::sleep(std::time::Duration::from_millis(20));
        let reply = dom.timer_tick(vec![], vec![]).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("TimeoutError:true"));
        assert_eq!(reply.timer_delay_ms, None);
    }
    #[test]
    fn interval_can_clear_itself_and_timer_errors_do_not_stop_others() {
        let (mut dom, first) = run(r#"
            let count = 0;
            const id = setInterval(() => { if (++count === 2) clearInterval(id); document.title = String(count); }, 4);
            setTimeout(() => { throw Error('timer failure'); }, 4);
        "#);
        assert!(first.timer_delay_ms.is_some());
        std::thread::sleep(std::time::Duration::from_millis(15));
        let mut errors = 0;
        for _ in 0..4 {
            let reply = dom.timer_tick(vec![], vec![]).unwrap();
            errors += reply.errors;
            if reply.timer_delay_ms.is_none() { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(errors, 1);
        assert_eq!(dom.title, "2");
        assert_eq!(timers::next_delay(&dom.timers, &mut dom.c).unwrap(), None);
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
    #[test]
    fn location_exposes_url_components() {
        let (_, reply) = Dom::start(PageData {
            url: "https://user:pass@[2001:db8::1]:8443/a%20b?q=x#top".into(),
            title: "T".into(), elements: vec![], modules: vec![],
            scripts: vec![r#"
                if (document.location !== window.location || String(location) !== location.href) throw Error('identity');
                document.title = [location.protocol, location.hostname, location.port, location.host,
                    location.pathname, location.search, location.hash, location.origin].join('|');
            "#.into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("https:|[2001:db8::1]|8443|[2001:db8::1]:8443|/a%20b|?q=x|#top|https://[2001:db8::1]:8443"));
    }
    #[test]
    fn url_search_params_parse_mutate_and_serialize() {
        let (_, reply) = run(r#"
            const p = new URLSearchParams('?a=1&a=2&x=hello+world&unicode=%E2%9C%93&bad=%FF&flag');
            if (p.size !== 6 || p.get('a') !== '1' || p.getAll('a').join('|') !== '1|2' ||
                p.get('x') !== 'hello world' || p.get('unicode') !== '✓' || p.get('bad') !== '�' || p.get('flag') !== '') throw Error('parse');
            if (!p.has('a', '2') || p.has('a', '3') || p.get('missing') !== null) throw Error('lookup');
            p.set('a', 'two words'); p.append('a', '~'); p.delete('a', '~'); p.append('b', '✓');
            if (p.toString() !== 'a=two+words&x=hello+world&unicode=%E2%9C%93&bad=%EF%BF%BD&flag=&b=%E2%9C%93') throw Error('encode');
            p.sort();
            if ([...p.keys()].join(',') !== 'a,b,bad,flag,unicode,x' || [...p.values()][0] !== 'two words') throw Error('sort');
            let count = 0; p.forEach((value, key, self) => { if (self !== p) throw Error('self'); count++; });
            if (count !== p.size || [...p][0].join('=') !== 'a=two words') throw Error('iteration');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn url_search_params_initializers_and_scalar_values() {
        let (_, reply) = run(r#"
            const a = new URLSearchParams([['x', 1], ['x', 2]]), b = new URLSearchParams(a);
            a.delete('x', 1);
            if (String(a) !== 'x=2' || String(b) !== 'x=1&x=2') throw Error('copy');
            const record = new URLSearchParams({q: 'a b', value: null});
            if (String(record) !== 'q=a+b&value=null' || String(new URLSearchParams(null)) !== 'null=') throw Error('init');
            record.set('surrogate', '\uD800');
            if (record.get('surrogate') !== '�' || !String(record).includes('%EF%BF%BD')) throw Error('usv');
            let threw = false; try { new URLSearchParams(['ab']); } catch { threw = true; }
            if (!threw) throw Error('pair');
            threw = false; try { record.append('missing'); } catch { threw = true; }
            if (!threw) throw Error('args');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn url_components_and_live_search_params() {
        let (_, reply) = run(r#"
            const u = new URL('../path?q=a%20b&x=1#frag', 'https://user:pass@example.org:8443/dir/page');
            if (u.href !== 'https://user:pass@example.org:8443/path?q=a%20b&x=1#frag' ||
                u.origin !== 'https://example.org:8443' || u.protocol !== 'https:' || u.username !== 'user' ||
                u.password !== 'pass' || u.host !== 'example.org:8443' || u.pathname !== '/path' || u.hash !== '#frag') throw Error('components');
            const params = u.searchParams;
            if (params !== u.searchParams || params.get('q') !== 'a b') throw Error('identity');
            params.append('q', 'c d');
            if (u.search !== '?q=a+b&x=1&q=c+d' || !u.href.includes('?q=a+b&x=1&q=c+d#frag')) throw Error('params update');
            u.search = '?next=✓&x=2';
            if (u.searchParams !== params || params.get('next') !== '✓' || params.has('q')) throw Error('search update');
            u.href = 'https://other.test/new?last=3';
            if (params !== u.searchParams || params.get('last') !== '3' || params.has('next')) throw Error('href update');
            u.hash = 'end'; u.pathname = '/space here';
            if (u.href !== 'https://other.test/space%20here?last=3#end' || String(u) !== u.toJSON()) throw Error('setters');
            params.delete('last'); if (u.search !== '' || u.href.includes('?')) throw Error('empty query');
            u.port = '1234'; u.host = '[::1]:443';
            if (u.host !== '[::1]' || u.hostname !== '[::1]' || u.port !== '' || u.origin !== 'https://[::1]') throw Error('host');
            const opaque = new URL('data:text/plain,hello'); opaque.pathname = 'ignored';
            if (opaque.pathname !== 'text/plain,hello' || opaque.origin !== 'null') throw Error('opaque');
            let threw = false; try { new URL('/relative'); } catch { threw = true; }
            if (!threw) throw Error('invalid');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn url_static_validation_and_host_setters() {
        let (_, reply) = run(r#"
            if (!URL.canParse('/x', 'https://example.org/base') || URL.canParse('/x') || URL.canParse('https://example.org', 'bad')) throw Error('canParse');
            const resolved = URL.parse('../path?q=1', 'https://example.org/dir/');
            if (!(resolved instanceof URL) || resolved.href !== 'https://example.org/path?q=1' || URL.parse('/x') !== null) throw Error('parse');
            let threw = false; try { URL.canParse(Symbol()); } catch { threw = true; }
            if (!threw) throw Error('symbol');
            threw = false; try { URL.parse(); } catch { threw = true; }
            if (!threw) throw Error('missing');
            const u = new URL('https://old.test:1234/path');
            u.host = 'new.test:44abc';
            if (u.href !== 'https://new.test:44/path') throw Error('host port prefix');
            u.host = 'next.test:70000';
            if (u.href !== 'https://next.test:44/path') throw Error('invalid port');
            u.host = '[::1]:443';
            if (u.href !== 'https://[::1]/path') throw Error('ipv6 default');
            u.port = '456abc'; if (u.port !== '456') throw Error('port prefix');
            u.hostname = 'host.test/path'; if (u.hostname !== 'host.test' || u.port !== '456') throw Error('hostname');
            u.protocol = 'http:ignored'; if (u.protocol !== 'http:') throw Error('protocol');
        "#);
        assert_eq!(reply.errors, 0);
    }
    #[test]
    fn location_empty_query_and_fragment_are_empty_strings() {
        let (_, reply) = Dom::start(PageData {
            url: "https://example.org/?#".into(), title: "T".into(), elements: vec![], modules: vec![],
            scripts: vec!["document.title = [location.pathname, location.search, location.hash, location.origin].join('|');".into()],
        }).unwrap();
        assert_eq!(reply.errors, 0);
        assert_eq!(reply.title.as_deref(), Some("/|||https://example.org"));
    }
}
