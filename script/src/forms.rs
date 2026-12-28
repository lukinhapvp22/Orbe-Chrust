use super::*;

type Tree = (Vec<Obj>, Vec<Option<usize>>, Vec<String>);

fn will_validate(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<bool> {
    if read_attribute(element, "disabled", c)?.is_some() { return Ok(false); }
    if matches!(tag, "fieldset" | "output") { return Ok(false); }
    if tag == "input" {
        let kind = read_attribute(element, "type", c)?.unwrap_or_else(|| "text".into()).to_ascii_lowercase();
        if matches!(kind.as_str(), "hidden" | "button" | "reset" | "submit" | "image") { return Ok(false); }
        if read_attribute(element, "readonly", c)?.is_some() { return Ok(false); }
    }
    if tag == "textarea" && read_attribute(element, "readonly", c)?.is_some() { return Ok(false); }
    Ok(matches!(tag, "button" | "input" | "select" | "textarea"))
}

fn validation_flags(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<(bool, bool, bool)> {
    if !will_validate(element, tag, c)? { return Ok((false, false, false)); }
    let custom = !prop(element, "__orbe_custom_validation_message", c)?.is_empty();
    let required = read_attribute(element, "required", c)?.is_some();
    let kind = if tag == "input" { read_attribute(element, "type", c)?.unwrap_or_else(|| "text".into()).to_ascii_lowercase() } else { String::new() };
    let value_missing = if tag == "input" && kind == "radio" {
            let group = val(element, "__orbe_radio_group", c)?.as_object().ok_or_else(|| error("Invalid radio group"))?;
            let length = val(&group, "length", c)?.to_length(c)?.min(256);
            let mut group_required = false;
            let mut group_checked = false;
            for member in 0..length {
                let radio = group.get(member as u32, c)?.as_object().ok_or_else(|| error("Invalid radio group"))?;
                group_required |= read_attribute(&radio, "required", c)?.is_some();
                group_checked |= val(&radio, "__orbe_checked", c)?.to_boolean();
            }
            group_required && !group_checked
    } else if !required { false } else if tag == "input" && kind == "checkbox" {
        !val(element, "__orbe_checked", c)?.to_boolean()
    } else if matches!(tag, "input" | "select" | "textarea") {
        prop(element, "value", c)?.is_empty()
    } else { prop(element, "value", c)?.is_empty() };
    Ok((value_missing, custom, value_missing || custom))
}

fn validity_object(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<V> {
    let result = obj(c);
    for name in ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError", "valid"] {
        let capture = (element.clone(), tag.to_owned(), name.to_owned());
        let getter = NativeFunction::from_copy_closure_with_captures(|_, _, (element, tag, name): &(Obj, String, String), c| {
            let (missing, custom, invalid) = validation_flags(element, tag, c)?;
            Ok(match name.as_str() {
                "valueMissing" => missing,
                "customError" => custom,
                "valid" => !invalid,
                _ => false,
            }.into())
        }, capture);
        result.define_property_or_throw(JsString::from(name), PropertyDescriptor::builder()
            .get(native(c, name, getter, false)).enumerable(true).configurable(false).build(), c)?;
    }
    Ok(result.into())
}

fn check_validity(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<bool> {
    if !validation_flags(element, tag, c)?.2 { return Ok(true); }
    let event = make_event("invalid", element, c)?;
    put(&event, "cancelable", true, c)?;
    let global = c.global_object();
    let doc = val(&global, "document", c)?.as_object().ok_or_else(|| error("Document unavailable"))?;
    let mut ancestors = vec![global, doc];
    let mut chain = Vec::new();
    let mut parent = val(element, "parentElement", c)?.as_object();
    while let Some(current) = parent {
        if chain.len() >= 32 { break; }
        parent = val(&current, "parentElement", c)?.as_object();
        chain.push(current);
    }
    ancestors.extend(chain.into_iter().rev());
    for ancestor in &ancestors {
        let _ = dispatch(ancestor, "invalid", &event, true, 1, c)?;
        if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        let _ = dispatch(element, "invalid", &event, true, 2, c)?;
        if !val(&event, "__orbe_immediate", c)?.to_boolean() {
            let _ = dispatch(element, "invalid", &event, false, 2, c)?;
        }
    }
    finish_event(&event, c)?;
    Ok(false)
}

fn install_validation(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<()> {
    put(element, "__orbe_custom_validation_message", js(""), c)?;
    let capture = (element.clone(), tag.to_owned());
    let getter = NativeFunction::from_copy_closure_with_captures(|_, _, (element, tag): &(Obj, String), c| {
        Ok(will_validate(element, tag, c)?.into())
    }, capture.clone());
    element.define_property_or_throw(JsString::from("willValidate"), PropertyDescriptor::builder()
        .get(native(c, "get willValidate", getter, false)).enumerable(true).configurable(true).build(), c)?;
    let getter = NativeFunction::from_copy_closure_with_captures(|_, _, (element, tag): &(Obj, String), c| validity_object(element, tag, c), capture.clone());
    element.define_property_or_throw(JsString::from("validity"), PropertyDescriptor::builder()
        .get(native(c, "get validity", getter, false)).enumerable(true).configurable(true).build(), c)?;
    let getter = NativeFunction::from_copy_closure_with_captures(|_, _, (element, tag): &(Obj, String), c| {
        let (missing, custom, invalid) = validation_flags(element, tag, c)?;
        if !invalid { return Ok(js("")); }
        if custom { return val(element, "__orbe_custom_validation_message", c); }
        Ok(js(if missing { "Please fill out this field." } else { "Invalid value." }))
    }, capture.clone());
    element.define_property_or_throw(JsString::from("validationMessage"), PropertyDescriptor::builder()
        .get(native(c, "get validationMessage", getter, false)).enumerable(true).configurable(true).build(), c)?;
    let check = NativeFunction::from_copy_closure_with_captures(|this, _, (_, tag): &(Obj, String), c| {
        let element = this.as_object().ok_or_else(|| error("Invalid control receiver"))?;
        Ok(check_validity(&element, tag, c)?.into())
    }, capture.clone());
    let check = native(c, "checkValidity", check, false);
    put(element, "checkValidity", check.clone(), c)?;
    put(element, "reportValidity", check, c)?;
    let setter = NativeFunction::from_copy_closure(|this, args, c| {
        let element = this.as_object().ok_or_else(|| error("Invalid control receiver"))?;
        let message = text(args.first().unwrap_or(&V::undefined()), c)?;
        put(&element, "__orbe_custom_validation_message", js(&message), c)?;
        Ok(V::undefined())
    });
    put(element, "setCustomValidity", native(c, "setCustomValidity", setter, false), c)?;
    Ok(())
}

fn owner(items: &[Obj], parents: &[Option<usize>], tags: &[String], index: usize, c: &mut Ctx) -> JsResult<Option<usize>> {
    if let Some(id) = read_attribute(&items[index], "form", c)? {
        if id.is_empty() { return Ok(None); }
        for (candidate, element) in items.iter().enumerate() {
            if prop(element, "id", c)? == id {
                return Ok((tags[candidate] == "form").then_some(candidate));
            }
        }
        return Ok(None);
    }
    let mut ancestor = parents[index];
    while let Some(index) = ancestor {
        if tags[index] == "form" { return Ok(Some(index)); }
        ancestor = parents[index];
    }
    Ok(None)
}

pub(super) fn radio_group(items: &[Obj], elements: &[Element], index: usize, c: &mut Ctx) -> JsResult<Vec<usize>> {
    if index >= items.len() || elements[index].tag != "input"
        || !read_attribute(&items[index], "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio")) {
        return Ok(Vec::new());
    }
    let Some(name) = read_attribute(&items[index], "name", c)?.filter(|name| !name.is_empty()) else { return Ok(vec![index]); };
    let parents: Vec<_> = elements.iter().enumerate().map(|(i, element)| element.parent.filter(|parent| *parent < i)).collect();
    let tags: Vec<_> = elements.iter().map(|element| element.tag.to_ascii_lowercase()).collect();
    let form = owner(items, &parents, &tags, index, c)?;
    let mut group = Vec::new();
    for (other, element) in items.iter().enumerate() {
        if tags[other] == "input"
            && read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio"))
            && read_attribute(element, "name", c)?.is_some_and(|other_name| other_name == name)
            && owner(items, &parents, &tags, other, c)? == form {
            group.push(other);
        }
    }
    Ok(group)
}

pub(super) fn install(doc: &Obj, items: &[Obj], elements: &[Element], parents: &[Option<usize>], tags: &[String], c: &mut Ctx) -> JsResult<()> {
    let get_by_tag = val(doc, "getElementsByTagName", c)?;
    let forms = get_by_tag.as_callable().ok_or_else(|| error("Collection unavailable"))?
        .call(&doc.clone().into(), &[js("form")], c)?;
    doc.define_property_or_throw(JsString::from("forms"), PropertyDescriptor::builder()
        .value(forms).writable(false).enumerable(true).configurable(true).build(), c)?;
    let factory = c.eval(Source::from_bytes(include_str!("live_collection.js")))?;
    let get_owner = NativeFunction::from_copy_closure_with_captures(|_, args, tree: &Tree, c| {
        let (items, parents, tags) = tree;
        let index = args.first().ok_or_else(|| error("Missing index"))?.to_u32(c)? as usize;
        if index >= items.len() { return Ok(V::null()); }
        Ok(owner(items, parents, tags, index, c)?.map_or_else(V::null, |id| items[id].clone().into()))
    }, (items.to_vec(), parents.to_vec(), tags.to_vec()));
    let get_owner = native(c, "form owner", get_owner, false).as_object().ok_or_else(|| error("Form owner unavailable"))?;
    let collect = NativeFunction::from_copy_closure_with_captures(|_, args, tree: &Tree, c| {
        let (items, parents, tags) = tree;
        let form = args.first().ok_or_else(|| error("Missing index"))?.to_u32(c)? as usize;
        let mut hits = Vec::new();
        for (index, element) in items.iter().enumerate() {
            if !matches!(tags[index].as_str(), "button" | "fieldset" | "input" | "output" | "select" | "textarea") { continue; }
            if tags[index] == "input" && read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("image")) { continue; }
            if owner(items, parents, tags, index, c)? == Some(form) { hits.push(V::from(element.clone())); }
        }
        Ok(JsArray::from_iter(hits, c).into())
    }, (items.to_vec(), parents.to_vec(), tags.to_vec()));
    let collect = native(c, "form elements", collect, false).as_object().ok_or_else(|| error("Collection unavailable"))?;
    let select_radio = NativeFunction::from_copy_closure_with_captures(|this, _, tree: &Tree, c| {
        let (items, parents, tags) = tree;
        let Some(index) = items.iter().position(|element| this.strict_equals(&V::from(element.clone()))) else { return Ok(V::undefined()); };
        if tags[index] != "input" || !read_attribute(&items[index], "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio")) {
            return Ok(V::undefined());
        }
        let Some(name) = read_attribute(&items[index], "name", c)?.filter(|name| !name.is_empty()) else { return Ok(V::undefined()); };
        let form = owner(items, parents, tags, index, c)?;
        for (other, element) in items.iter().enumerate() {
            if other == index || tags[other] != "input" || !val(element, "__orbe_checked", c)?.to_boolean() { continue; }
            if read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio"))
                && read_attribute(element, "name", c)?.is_some_and(|other_name| other_name == name)
                && owner(items, parents, tags, other, c)? == form {
                // The group algorithm changes checkedness without dirtying the other control.
                put(element, "__orbe_checked", false, c)?;
            }
        }
        Ok(V::undefined())
    }, (items.to_vec(), parents.to_vec(), tags.to_vec()));
    let select_radio = native(c, "select radio", select_radio, false);
    for (index, element) in items.iter().enumerate() {
        if tags[index] == "input" && !val(element, "__orbe_checked", c)?.is_undefined() {
            put(element, "__orbe_radio_select", select_radio.clone(), c)?;
            if read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio")) {
                let group = radio_group(items, elements, index, c)?;
                let group = JsArray::from_iter(group.into_iter().map(|member| V::from(items[member].clone())), c);
                put(element, "__orbe_radio_group", group, c)?;
            }
        }
        if matches!(tags[index].as_str(), "button" | "fieldset" | "input" | "output" | "select" | "textarea") {
            let getter = NativeFunction::from_copy_closure_with_captures(|_, _, capture: &(Obj, u32), c| {
                capture.0.call(&V::undefined(), &[capture.1.into()], c)
            }, (get_owner.clone(), index as u32));
            element.define_property_or_throw(JsString::from("form"), PropertyDescriptor::builder()
                .get(native(c, "get form", getter, false)).enumerable(true).configurable(true).build(), c)?;
        }
        if matches!(tags[index].as_str(), "button" | "input" | "select" | "textarea") {
            install_validation(element, &tags[index], c)?;
        }
        if tags[index] != "form" { continue; }
        let find = NativeFunction::from_copy_closure_with_captures(|_, _, capture: &(Obj, u32), c| {
            capture.0.call(&V::undefined(), &[capture.1.into()], c)
        }, (collect.clone(), index as u32));
        let collection = factory.as_callable().ok_or_else(|| error("Collection unavailable"))?
            .call(&V::undefined(), &[native(c, "find", find, false), true.into(), true.into()], c)?;
        let collection_obj = collection.as_object().ok_or_else(|| error("Collection unavailable"))?;
        element.define_property_or_throw(JsString::from("elements"), PropertyDescriptor::builder()
            .value(collection).writable(false).enumerable(true).configurable(true).build(), c)?;
        let length = NativeFunction::from_copy_closure_with_captures(|_, _, collection: &Obj, c| val(collection, "length", c), collection_obj);
        element.define_property_or_throw(JsString::from("length"), PropertyDescriptor::builder()
            .get(native(c, "get length", length, false)).enumerable(true).configurable(true).build(), c)?;
        let validate = NativeFunction::from_copy_closure(|this, _, c| {
            let form = this.as_object().ok_or_else(|| error("Invalid form receiver"))?;
            let controls = val(&form, "elements", c)?.as_object().ok_or_else(|| error("Invalid form controls"))?;
            let length = val(&controls, "length", c)?.to_length(c)?.min(800);
            let mut valid = true;
            for index in 0..length {
                let control = controls.get(index as u32, c)?.as_object().ok_or_else(|| error("Invalid form control"))?;
                if let Some(check) = val(&control, "checkValidity", c)?.as_callable() {
                    valid &= check.call(&control.clone().into(), &[], c)?.to_boolean();
                }
            }
            Ok(valid.into())
        });
        let validate = native(c, "checkValidity", validate, false);
        put(element, "checkValidity", validate.clone(), c)?;
        put(element, "reportValidity", validate, c)?;
    }
    Ok(())
}
