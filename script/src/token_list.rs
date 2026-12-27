use super::*;

fn tokens(element: &Obj, context: &mut Ctx) -> JsResult<Vec<String>> {
    let class = prop(element, "className", context)?;
    let mut result = Vec::new();
    for token in class.split(html_space).filter(|token| !token.is_empty()) {
        if !result.iter().any(|item| item == token) {
            result.push(token.to_owned());
        }
    }
    Ok(result)
}

fn token(value: &V, context: &mut Ctx) -> JsResult<String> {
    let value = text(value, context)?;
    if value.is_empty()
        || value
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
    {
        return Err(error("Token de classe inválido"));
    }
    Ok(value)
}

#[derive(Clone, Copy)]
enum Operation {
    Contains,
    Add,
    Remove,
    Toggle,
    Replace,
    Item,
}

pub(super) fn install(element: &Obj, factory: &V, context: &mut Ctx) -> JsResult<()> {
    let list = obj(context);
    let length = NativeFunction::from_copy_closure_with_captures(|_, _, element: &Obj, c| {
        Ok((tokens(element, c)?.len() as u32).into())
    }, element.clone());
    list.define_property_or_throw(JsString::from("length"), PropertyDescriptor::builder()
        .get(native(context, "get length", length, false)).configurable(true).build(), context)?;
    let value_get = NativeFunction::from_copy_closure_with_captures(|_, _, element: &Obj, c| {
        val(element, "className", c)
    }, element.clone());
    let value_set = NativeFunction::from_copy_closure_with_captures(|_, args, element: &Obj, c| {
        let value = text(args.first().unwrap_or(&V::undefined()), c)?;
        put(element, "className", js(&value), c)?;
        Ok(V::undefined())
    }, element.clone());
    list.define_property_or_throw(JsString::from("value"), PropertyDescriptor::builder()
        .get(native(context, "get value", value_get.clone(), false))
        .set(native(context, "set value", value_set, false)).configurable(true).build(), context)?;
    put(&list, "toString", native(context, "toString", value_get, false), context)?;
    for (name, operation) in [
        ("contains", Operation::Contains),
        ("add", Operation::Add),
        ("remove", Operation::Remove),
        ("toggle", Operation::Toggle),
        ("replace", Operation::Replace),
        ("item", Operation::Item),
    ] {
        let function = NativeFunction::from_copy_closure_with_captures(
            move |_, args, element: &Obj, context| {
                let mut items = tokens(element, context)?;
                let required = match operation {
                    Operation::Item | Operation::Contains | Operation::Toggle => 1,
                    Operation::Replace => 2,
                    _ => 0,
                };
                if args.len() < required { return Err(error("Not enough arguments")); }
                if let Operation::Item = operation {
                    let index = args.first().unwrap_or(&V::undefined()).to_u32(context)? as usize;
                    return Ok(items.get(index).map_or_else(V::null, |item| js(item)));
                }
                let mut result = V::undefined();
                match operation {
                    Operation::Contains | Operation::Toggle | Operation::Replace => {
                        let old = token(args.first().unwrap_or(&V::undefined()), context)?;
                        let index = items.iter().position(|item| item == &old);
                        match operation {
                            Operation::Contains => return Ok(index.is_some().into()),
                            Operation::Toggle => {
                                let enabled = args.get(1).filter(|value| !value.is_undefined()).map_or(index.is_none(), V::to_boolean);
                                match (enabled, index) {
                                    (true, None) => items.push(old),
                                    (false, Some(index)) => {
                                        items.remove(index);
                                    }
                                    _ => return Ok(enabled.into()),
                                }
                                result = enabled.into();
                            }
                            Operation::Replace => {
                                let new = token(args.get(1).unwrap_or(&V::undefined()), context)?;
                                let Some(index) = index else {
                                    return Ok(false.into());
                                };
                                if old == new {
                                    return Ok(true.into());
                                }
                                if let Some(existing) = items.iter().position(|item| item == &new) {
                                    let first = index.min(existing);
                                    items.remove(index.max(existing));
                                    items[first] = new;
                                } else {
                                    items[index] = new;
                                }
                                result = true.into();
                            }
                            _ => unreachable!(),
                        }
                    }
                    Operation::Add | Operation::Remove => {
                        let values = args
                            .iter()
                            .map(|arg| token(arg, context))
                            .collect::<JsResult<Vec<_>>>()?;
                        for value in values {
                            if matches!(operation, Operation::Add) {
                                if !items.contains(&value) {
                                    items.push(value);
                                }
                            } else {
                                items.retain(|item| item != &value);
                            }
                        }
                    }
                    Operation::Item => unreachable!(),
                }
                put(element, "className", js(&items.join(" ")), context)?;
                Ok(result)
            },
            element.clone(),
        );
        put(&list, name, native(context, name, function, false), context)?;
    }
    let proxy = factory.as_callable().ok_or_else(|| error("Token list unavailable"))?
        .call(&V::undefined(), &[list.into()], context)?;
    element.define_property_or_throw(JsString::from("classList"), PropertyDescriptor::builder()
        .value(proxy).writable(false).enumerable(true).configurable(true).build(), context)?;
    Ok(())
}
