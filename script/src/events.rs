use super::*;

type EventTree = (Vec<Obj>, Vec<Option<usize>>, Obj, Obj);

fn create(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let kind = text(args.first().ok_or_else(|| error("Missing event type"))?, c)?;
    if kind.len() > 256 { return Err(error("Event type too long")); }
    let options = match args.get(1) {
        None => None,
        Some(value) if value.is_null_or_undefined() => None,
        Some(value) => Some(value.as_object().ok_or_else(|| error("Invalid event options"))?),
    };
    let dummy = obj(c);
    let event = make_event(&kind, &dummy, c)?;
    put(&event, "__orbe_dispatching", false, c)?;
    put(&event, "target", V::null(), c)?;
    put(&event, "__orbe_trusted", false, c)?;
    for key in ["bubbles", "cancelable", "composed"] {
        let enabled = if let Some(options) = &options { val(options, key, c)?.to_boolean() } else { false };
        put(&event, key, enabled, c)?;
    }
    Ok(event.into())
}

fn dispatch_synthetic(this: &V, args: &[V], tree: &EventTree, c: &mut Ctx) -> JsResult<V> {
    let (items, parents, doc, global) = tree;
    let target = this.as_object().ok_or_else(|| error("Invalid event target"))?;
    let event = args.first().and_then(V::as_object).ok_or_else(|| error("Expected Event"))?;
    if !val(&event, "__orbe_event_brand", c)?.to_boolean() { return Err(error("Expected Event")); }
    if val(&event, "__orbe_dispatching", c)?.to_boolean() { return Err(error("Event is already being dispatched")); }
    let kind = prop(&event, "type", c)?;
    if kind.is_empty() || kind.len() > 256 { return Err(error("Invalid event type")); }
    let mut ancestors = Vec::new();
    if this.strict_equals(&V::from(global.clone())) {
        // Window has no parent event target.
    } else if this.strict_equals(&V::from(doc.clone())) {
        ancestors.push(global.clone());
    } else {
        let index = items.iter().position(|element| this.strict_equals(&V::from(element.clone())))
            .ok_or_else(|| error("Invalid event target"))?;
        ancestors.push(global.clone());
        ancestors.push(doc.clone());
        let mut chain = Vec::new();
        let mut current = parents[index];
        while let Some(index) = current {
            if chain.len() >= 31 { break; }
            chain.push(items[index].clone());
            current = parents[index];
        }
        ancestors.extend(chain.into_iter().rev());
    }
    put(&event, "target", target.clone(), c)?;
    put(&event, "__orbe_trusted", false, c)?;
    put(&event, "__orbe_dispatching", true, c)?;
    let result: JsResult<bool> = (|| {
        for ancestor in &ancestors {
            let _ = dispatch(ancestor, &kind, &event, true, 1, c)?;
            if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
        }
        if !val(&event, "__orbe_stopped", c)?.to_boolean() {
            let _ = dispatch(&target, &kind, &event, true, 2, c)?;
            if !val(&event, "__orbe_immediate", c)?.to_boolean() {
                let _ = dispatch(&target, &kind, &event, false, 2, c)?;
            }
        }
        if val(&event, "bubbles", c)?.to_boolean() && !val(&event, "__orbe_stopped", c)?.to_boolean() {
            for ancestor in ancestors.iter().rev() {
                let _ = dispatch(ancestor, &kind, &event, false, 3, c)?;
                if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
            }
        }
        Ok(!val(&event, "__orbe_default_prevented", c)?.to_boolean())
    })();
    finish_event(&event, c)?;
    Ok(result?.into())
}

pub(super) fn install(doc: &Obj, items: &[Obj], parents: &[Option<usize>], c: &mut Ctx) -> JsResult<()> {
    let global = c.global_object();
    let factory = c.eval(Source::from_bytes(include_str!("events.js")))?;
    let constructors = factory.as_callable().ok_or_else(|| error("Events unavailable"))?
        .call(&V::undefined(), &[native(c, "create event", NativeFunction::from_fn_ptr(create), false)], c)?
        .as_object().ok_or_else(|| error("Events unavailable"))?;
    for name in ["Event", "CustomEvent"] { put(&global, name, val(&constructors, name, c)?, c)?; }
    let event_constructor = val(&constructors, "Event", c)?.as_object().ok_or_else(|| error("Event unavailable"))?;
    put(&global, "__orbe_event_prototype", val(&event_constructor, "prototype", c)?, c)?;
    let function = NativeFunction::from_copy_closure_with_captures(dispatch_synthetic,
        (items.to_vec(), parents.to_vec(), doc.clone(), global.clone()));
    let method = native(c, "dispatchEvent", function, false);
    put(&global, "dispatchEvent", method.clone(), c)?;
    put(doc, "dispatchEvent", method.clone(), c)?;
    for element in items { put(element, "dispatchEvent", method.clone(), c)?; }
    Ok(())
}
