use super::*;

type Tree = (Vec<Obj>, Vec<Option<usize>>, Vec<String>);

pub(super) fn input_type(element: &Obj, c: &mut Ctx) -> JsResult<String> {
    let kind = read_attribute(element, "type", c)?.unwrap_or_else(|| "text".into()).to_ascii_lowercase();
    Ok(if matches!(kind.as_str(), "button" | "checkbox" | "color" | "date" | "datetime-local" | "email" | "file" | "hidden" | "image" | "month" | "number" | "password" | "radio" | "range" | "reset" | "search" | "submit" | "tel" | "text" | "time" | "url" | "week") { kind } else { "text".into() })
}

fn will_validate(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<bool> {
    if read_attribute(element, "disabled", c)?.is_some() { return Ok(false); }
    if matches!(tag, "fieldset" | "output") { return Ok(false); }
    if tag == "button" {
        let kind = read_attribute(element, "type", c)?.unwrap_or_else(|| "submit".into()).to_ascii_lowercase();
        if matches!(kind.as_str(), "button" | "reset") { return Ok(false); }
    }
    let mut ancestor = val(element, "parentElement", c)?.as_object();
    while let Some(current) = ancestor {
        let name = prop(&current, "tagName", c)?.to_ascii_lowercase();
        if name == "fieldset" && read_attribute(&current, "disabled", c)?.is_some() {
            let first_legend = val(&current, "__orbe_first_legend", c)?.as_object();
            let mut inside_first_legend = false;
            if let Some(legend) = first_legend {
                let mut node = Some(element.clone());
                while let Some(candidate) = node {
                    if V::from(candidate.clone()).strict_equals(&V::from(legend.clone())) { inside_first_legend = true; break; }
                    node = val(&candidate, "parentElement", c)?.as_object();
                }
            }
            if !inside_first_legend { return Ok(false); }
        }
        ancestor = val(&current, "parentElement", c)?.as_object();
    }
    if tag == "input" {
        let kind = input_type(element, c)?;
        if matches!(kind.as_str(), "hidden" | "button" | "reset" | "submit" | "image") { return Ok(false); }
        if read_attribute(element, "readonly", c)?.is_some()
            && matches!(kind.as_str(), "text" | "search" | "url" | "tel" | "email" | "password") {
            return Ok(false);
        }
    }
    if tag == "textarea" && read_attribute(element, "readonly", c)?.is_some() { return Ok(false); }
    Ok(matches!(tag, "button" | "input" | "select" | "textarea"))
}

#[derive(Default)]
struct Validity {
    value_missing: bool,
    type_mismatch: bool,
    pattern_mismatch: bool,
    too_long: bool,
    too_short: bool,
    range_underflow: bool,
    range_overflow: bool,
    step_mismatch: bool,
    bad_input: bool,
    custom_error: bool,
}
impl Validity {
    fn valid(&self) -> bool {
        !(self.value_missing || self.type_mismatch || self.pattern_mismatch || self.too_long
            || self.too_short || self.range_underflow || self.range_overflow || self.step_mismatch
            || self.bad_input || self.custom_error)
    }
}

fn email_valid(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else { return false };
    if local.is_empty() || local.len() > 64 || domain.is_empty() || domain.len() > 255
        || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    if !local.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&byte)) {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty() && label.len() <= 63 && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn valid_value(value: &str, multiple: bool) -> bool {
    if multiple { value.split(',').all(|address| email_valid(address.trim_matches(|ch: char| ch.is_ascii_whitespace()))) }
    else { email_valid(value) }
}

fn pattern_mismatch(pattern: &str, value: &str, c: &mut Ctx) -> bool {
    if pattern.len() > 1024 || value.len() > 65536 { return false; }
    let source = format!("^(?:{pattern})(?![\\s\\S])");
    let Ok(regex) = boa_engine::object::builtins::JsRegExp::new(js(&source), js("u"), c) else {
        return false;
    };
    !regex.test(js(value), c).unwrap_or(false)
}

fn date_number(value: &str) -> Option<f64> {
    let (year, rest) = value.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if year.len() < 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) || month.len() != 2 || day.len() != 2 { return None; }
    let year = year.parse::<i64>().ok()?;
    let month = month.parse::<i64>().ok()?;
    let day = day.parse::<i64>().ok()?;
    if year < 1 || !(1..=12).contains(&month) { return None; }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day < 1 || day > month_days[(month - 1) as usize] { return None; }
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some((era * 146_097 + day_of_era - 719_468) as f64)
}

fn time_number(value: &str) -> Option<f64> {
    let (hour, remainder) = value.split_once(':')?;
    if hour.len() != 2 || !hour.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let hour = hour.parse::<u32>().ok()?;
    let (minute, seconds) = if let Some((minute, seconds)) = remainder.split_once(':') { (minute, Some(seconds)) } else { (remainder, None) };
    if minute.len() != 2 || !minute.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let minute = minute.parse::<u32>().ok()?;
    let mut second_value = 0.0;
    if let Some(seconds) = seconds {
        let (whole, fraction) = if let Some((whole, fraction)) = seconds.split_once('.') { (whole, Some(fraction)) } else { (seconds, None) };
        if whole.len() != 2 || !whole.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
        let whole = whole.parse::<u32>().ok()?;
        if let Some(fraction) = fraction {
            if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
            second_value = format!("{whole}.{fraction}").parse::<f64>().ok()?;
        } else { second_value = f64::from(whole); }
        if second_value >= 60.0 { return None; }
    }
    if hour > 23 || minute > 59 { return None; }
    Some((f64::from(hour * 3600 + minute * 60) + second_value) * 1000.0)
}

fn month_number(value: &str) -> Option<f64> {
    let (year, month) = value.split_once('-')?;
    if year.len() < 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) || month.len() != 2 || !month.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let year = year.parse::<i64>().ok()?;
    let month = month.parse::<i64>().ok()?;
    if year < 1 || !(1..=12).contains(&month) { return None; }
    Some(((year - 1970) * 12 + month - 1) as f64)
}

fn week_number(value: &str) -> Option<f64> {
    let (year, week) = value.split_once("-W")?;
    if year.len() < 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) || week.len() != 2 || !week.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let year = year.parse::<i64>().ok()?;
    let week = week.parse::<i64>().ok()?;
    if year < 1 { return None; }
    let jan_first = date_number(&format!("{year:04}-01-01"))? as i64;
    let weekday = (jan_first + 3).rem_euclid(7);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let weeks_in_year = if weekday == 3 || (weekday == 2 && leap) { 53 } else { 52 };
    if !(1..=weeks_in_year).contains(&week) { return None; }
    Some((jan_first - weekday + (week - 1) * 7) as f64)
}

fn numeric_value(kind: &str, value: &str) -> Option<f64> {
    if kind == "date" { date_number(value) }
    else if kind == "time" { time_number(value) }
    else if kind == "month" { month_number(value) }
    else if kind == "week" { week_number(value) }
    else if kind == "datetime-local" {
        let (date, time) = value.split_once('T')?;
        Some(date_number(date)? * 86_400_000.0 + time_number(time)?)
    }
    else { value.parse::<f64>().ok().filter(|number| number.is_finite()) }
}

pub(super) fn range_default_value(element: &Obj, c: &mut Ctx) -> JsResult<String> {
    let min = read_attribute(element, "min", c)?.and_then(|value| value.parse::<f64>().ok()).filter(|value| value.is_finite()).unwrap_or(0.0);
    let max = read_attribute(element, "max", c)?.and_then(|value| value.parse::<f64>().ok()).filter(|value| value.is_finite()).unwrap_or(100.0).max(min);
    let middle = min + (max - min) / 2.0;
    let step = match read_attribute(element, "step", c)? {
        Some(step) if step.eq_ignore_ascii_case("any") => return Ok(middle.to_string()),
        Some(step) => step.parse::<f64>().ok().filter(|step| step.is_finite() && *step > 0.0).unwrap_or(1.0),
        None => 1.0,
    };
    Ok((min + ((middle - min) / step).round() * step).clamp(min, max).to_string())
}

pub(super) fn sanitize_input_value(element: &Obj, value: &str, c: &mut Ctx) -> JsResult<String> {
    let kind = input_type(element, c)?;
    let clean = match kind.as_str() {
        "color" => {
            if value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit()) {
                value.to_ascii_lowercase()
            } else { "#000000".into() }
        }
        "number" => {
            if value.is_empty() || numeric_value("number", value).is_some() { value.into() } else { String::new() }
        }
        "date" | "time" | "month" | "week" | "datetime-local" => {
            if value.is_empty() || numeric_value(&kind, value).is_some() { value.into() } else { String::new() }
        }
        "range" => {
            if value.is_empty() { range_default_value(element, c)? }
            else if let Some(number) = numeric_value("number", value) {
                let min = read_attribute(element, "min", c)?.and_then(|value| value.parse::<f64>().ok()).filter(|value| value.is_finite()).unwrap_or(0.0);
                let max = read_attribute(element, "max", c)?.and_then(|value| value.parse::<f64>().ok()).filter(|value| value.is_finite()).unwrap_or(100.0).max(min);
                number.clamp(min, max).to_string()
            } else { range_default_value(element, c)? }
        }
        "email" | "url" => value.chars().filter(|character| !matches!(character, '\r' | '\n')).collect(),
        "file" => String::new(),
        _ => value.into(),
    };
    Ok(clean)
}

fn numeric_flags(element: &Obj, kind: &str, value: &str, c: &mut Ctx) -> JsResult<(bool, bool, bool, bool)> {
    if value.is_empty() { return Ok((false, false, false, false)); }
    let Some(mut number) = numeric_value(kind, value) else {
        return Ok((false, false, false, kind != "range"));
    };
    let mut min = read_attribute(element, "min", c)?.and_then(|value| numeric_value(kind, &value));
    let mut max = read_attribute(element, "max", c)?.and_then(|value| numeric_value(kind, &value));
    if kind == "range" {
        let lower = min.unwrap_or(0.0);
        let upper = max.unwrap_or(100.0).max(lower);
        min = Some(lower);
        max = Some(upper);
        number = number.clamp(lower, upper);
    }
    let underflow = min.is_some_and(|min| number < min);
    let overflow = max.is_some_and(|max| number > max);
    let time_step = matches!(kind, "time" | "datetime-local");
    let week_step = kind == "week";
    let default_step = if time_step { 60_000.0 } else if week_step { 7.0 } else { 1.0 };
    let step = match read_attribute(element, "step", c)? {
        Some(step) if step.eq_ignore_ascii_case("any") => return Ok((underflow, overflow, false, false)),
        Some(step) => step.parse::<f64>().ok().filter(|step| step.is_finite() && *step > 0.0)
            .map(|step| if time_step { step * 1000.0 } else if week_step { step * 7.0 } else { step }).unwrap_or(default_step),
        None => default_step,
    };
    let base = if let Some(min) = min { min } else {
        read_attribute(element, "value", c)?.and_then(|value| numeric_value(kind, &value)).unwrap_or(if week_step { -3.0 } else { 0.0 })
    };
    let quotient = (number - base) / step;
    let mismatch = (quotient - quotient.round()).abs() > 1e-9 * quotient.abs().max(1.0);
    Ok((underflow, overflow, mismatch, false))
}

fn validation_flags(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<Validity> {
    let mut flags = Validity::default();
    if !will_validate(element, tag, c)? { return Ok(flags); }
    flags.custom_error = !prop(element, "__orbe_custom_validation_message", c)?.is_empty();
    let kind = if tag == "input" { input_type(element, c)? } else { String::new() };
    let required = read_attribute(element, "required", c)?.is_some();
    let mut value = if matches!(tag, "input" | "select" | "textarea") { prop(element, "value", c)? } else { String::new() };
    if tag == "input" && kind == "email" {
        value = value.trim_matches(|character| matches!(character, '\t' | '\n' | '\u{000c}' | '\r' | ' ')).to_owned();
    }
    if tag == "input" && kind == "radio" {
        let group_value = val(element, "__orbe_radio_group", c)?;
        let group_value = if let Some(group) = group_value.as_callable() {
            group.call(&V::from(element.clone()), &[], c)?
        } else { group_value };
        let group = group_value.as_object().ok_or_else(|| error("Invalid radio group"))?;
        let length = val(&group, "length", c)?.to_length(c)?.min(256);
        let mut group_required = false;
        let mut group_checked = false;
        for member in 0..length {
            let radio = group.get(member as u32, c)?.as_object().ok_or_else(|| error("Invalid radio group"))?;
            group_required |= read_attribute(&radio, "required", c)?.is_some();
            group_checked |= val(&radio, "__orbe_checked", c)?.to_boolean();
        }
        flags.value_missing = group_required && !group_checked;
    } else if required && tag == "input" && kind == "checkbox" {
        flags.value_missing = !val(element, "__orbe_checked", c)?.to_boolean();
    } else if required && !(tag == "input" && matches!(kind.as_str(), "color" | "range")) {
        flags.value_missing = value.is_empty();
    }
    if !value.is_empty() {
        if tag == "input" && kind == "email" {
            flags.type_mismatch = !valid_value(&value, read_attribute(element, "multiple", c)?.is_some());
        } else if tag == "input" && kind == "url" {
            flags.type_mismatch = url::Url::parse(&value).is_err();
        }
        if tag == "input" && matches!(kind.as_str(), "text" | "search" | "url" | "tel" | "email" | "password") {
            if let Some(pattern) = read_attribute(element, "pattern", c)? {
                flags.pattern_mismatch = pattern_mismatch(&pattern, &value, c);
            }
        }
        if matches!(kind.as_str(), "text" | "search" | "url" | "tel" | "email" | "password") || tag == "textarea" {
            let length = value.encode_utf16().count();
            let min = read_attribute(element, "minlength", c)?.and_then(|value| value.parse::<usize>().ok());
            let max = read_attribute(element, "maxlength", c)?.and_then(|value| value.parse::<usize>().ok());
            if val(element, "__orbe_user_edited", c)?.to_boolean() {
                flags.too_short = min.is_some_and(|min| length < min);
                flags.too_long = max.is_some_and(|max| length > max);
            }
        }
        if tag == "input" && matches!(kind.as_str(), "number" | "range" | "date" | "time" | "month" | "week" | "datetime-local") {
            let (underflow, overflow, step, bad_input) = numeric_flags(element, &kind, &value, c)?;
            flags.range_underflow = underflow;
            flags.range_overflow = overflow;
            flags.step_mismatch = step;
            flags.bad_input = bad_input;
        }
    }
    Ok(flags)
}

fn validity_object(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<V> {
    let result = obj(c);
    for name in ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError", "valid"] {
        let capture = (element.clone(), tag.to_owned(), name.to_owned());
        let getter = NativeFunction::from_copy_closure_with_captures(|_, _, (element, tag, name): &(Obj, String, String), c| {
            let flags = validation_flags(element, tag, c)?;
            Ok(match name.as_str() {
                "valueMissing" => flags.value_missing,
                "typeMismatch" => flags.type_mismatch,
                "patternMismatch" => flags.pattern_mismatch,
                "tooLong" => flags.too_long,
                "tooShort" => flags.too_short,
                "rangeUnderflow" => flags.range_underflow,
                "rangeOverflow" => flags.range_overflow,
                "stepMismatch" => flags.step_mismatch,
                "badInput" => flags.bad_input,
                "customError" => flags.custom_error,
                "valid" => flags.valid(),
                _ => false,
            }.into())
        }, capture);
        result.define_property_or_throw(JsString::from(name), PropertyDescriptor::builder()
            .get(native(c, name, getter, false)).enumerable(true).configurable(false).build(), c)?;
    }
    Ok(result.into())
}

fn check_validity(element: &Obj, tag: &str, c: &mut Ctx) -> JsResult<bool> {
    if validation_flags(element, tag, c)?.valid() { return Ok(true); }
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
    put(element, "__orbe_user_edited", false, c)?;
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
        let flags = validation_flags(element, tag, c)?;
        if flags.valid() { return Ok(js("")); }
        if flags.custom_error { return val(element, "__orbe_custom_validation_message", c); }
        let message = if flags.value_missing { "Please fill out this field." }
            else if flags.type_mismatch { "Please enter a valid value." }
            else if flags.pattern_mismatch { "Please match the requested format." }
            else if flags.too_short { "Please lengthen this text." }
            else if flags.too_long { "Please shorten this text." }
            else if flags.range_underflow { "Value is below the allowed minimum." }
            else if flags.range_overflow { "Value is above the allowed maximum." }
            else if flags.step_mismatch { "Please enter a valid step value." }
            else { "Invalid value." };
        Ok(js(message))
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
    let parents: Vec<_> = elements.iter().enumerate().map(|(i, element)| element.parent.filter(|parent| *parent < i)).collect();
    let tags: Vec<_> = elements.iter().map(|element| element.tag.to_ascii_lowercase()).collect();
    radio_group_in_tree(items, &parents, &tags, index, c)
}

fn radio_group_in_tree(items: &[Obj], parents: &[Option<usize>], tags: &[String], index: usize, c: &mut Ctx) -> JsResult<Vec<usize>> {
    if index >= items.len() || tags[index] != "input"
        || !read_attribute(&items[index], "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio")) {
        return Ok(Vec::new());
    }
    let Some(name) = read_attribute(&items[index], "name", c)?.filter(|name| !name.is_empty()) else { return Ok(vec![index]); };
    let form = owner(items, parents, tags, index, c)?;
    let mut group = Vec::new();
    for (other, element) in items.iter().enumerate() {
        if tags[other] == "input"
            && read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio"))
            && read_attribute(element, "name", c)?.is_some_and(|other_name| other_name == name)
            && owner(items, parents, tags, other, c)? == form {
            group.push(other);
        }
    }
    Ok(group)
}

fn reset_form(doc: &Obj, form_index: usize, items: &[Obj], parents: &[Option<usize>], tags: &[String], c: &mut Ctx) -> JsResult<()> {
    let form = items.get(form_index).ok_or_else(|| error("Invalid form receiver"))?;
    let event = make_event("reset", form, c)?;
    let mut ancestors = Vec::new();
    let mut parent = parents.get(form_index).copied().flatten();
    while let Some(index) = parent {
        if index >= items.len() || ancestors.len() >= 32 { break; }
        ancestors.push(items[index].clone());
        parent = parents[index];
    }
    let global = c.global_object();
    for target in [global.clone(), doc.clone()] {
        dispatch(&target, "reset", &event, true, 1, c)?;
        if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        for ancestor in ancestors.iter().rev() {
            dispatch(ancestor, "reset", &event, true, 1, c)?;
            if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
        }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        dispatch(form, "reset", &event, true, 2, c)?;
        if !val(&event, "__orbe_immediate", c)?.to_boolean() { dispatch(form, "reset", &event, false, 2, c)?; }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        for ancestor in &ancestors {
            dispatch(ancestor, "reset", &event, false, 3, c)?;
            if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
        }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        dispatch(doc, "reset", &event, false, 3, c)?;
        dispatch(&global, "reset", &event, false, 3, c)?;
    }
    let canceled = val(&event, "__orbe_default_prevented", c)?.to_boolean();
    finish_event(&event, c)?;
    if canceled { return Ok(()); }
    for (index, element) in items.iter().enumerate() {
        if owner(items, parents, tags, index, c)? != Some(form_index) { continue; }
        if tags[index] == "input" {
            let default_value = if let Some(value) = read_attribute(element, "value", c)? {
                sanitize_input_value(element, &value, c)?
            } else { match input_type(element, c)?.as_str() {
                "checkbox" | "radio" => "on".into(),
                "range" => range_default_value(element, c)?,
                "color" => "#000000".into(),
                _ => String::new(),
            }};
            put(element, "__orbe_input_value", js(&default_value), c)?;
            put(element, "__orbe_value_dirty", false, c)?;
            put(element, "__orbe_user_edited", false, c)?;
            put(element, "__orbe_checked", read_attribute(element, "checked", c)?.is_some(), c)?;
            put(element, "__orbe_checked_dirty", false, c)?;
            if val(element, "__orbe_checked", c)?.to_boolean() { sync_radio_group(element, c)?; }
        } else if tags[index] == "textarea" {
            put(element, "value", js(&prop(element, "textContent", c)?), c)?;
            put(element, "__orbe_user_edited", false, c)?;
        }
    }
    Ok(())
}

pub(super) fn submit_form(doc: &Obj, form_index: usize, items: &[Obj], parents: &[Option<usize>], submitter: Option<Obj>, validate: bool, dispatch_event: bool, c: &mut Ctx) -> JsResult<()> {
    let form = items.get(form_index).ok_or_else(|| error("Invalid form receiver"))?;
    let submitter_index = submitter.as_ref().and_then(|button| items.iter().position(|item| V::from(item.clone()).strict_equals(&V::from(button.clone()))));
    let record_submission = |c: &mut Ctx, canceled: bool| -> JsResult<()> {
        let data = JsArray::from_iter([
            V::from(form_index as u32),
            submitter_index.map_or_else(V::null, |index| V::from(index as u32)),
            canceled.into(),
        ], c);
        put(doc, "__orbe_pending_submission", data, c)
    };
    if validate {
        let bypass = read_attribute(form, "novalidate", c)?.is_some()
            || if let Some(button) = &submitter { read_attribute(button, "formnovalidate", c)?.is_some() } else { false };
        if !bypass {
            let check = val(form, "checkValidity", c)?;
            if let Some(check) = check.as_callable() {
                if !check.call(&V::from(form.clone()), &[], c)?.to_boolean() { return Ok(()); }
            }
        }
    }
    if !dispatch_event { record_submission(c, false)?; return Ok(()); }
    let event = make_event("submit", form, c)?;
    put(&event, "submitter", submitter.map_or_else(V::null, V::from), c)?;
    let mut ancestors = Vec::new();
    let mut parent = parents.get(form_index).copied().flatten();
    while let Some(index) = parent {
        if index >= items.len() || ancestors.len() >= 32 { break; }
        ancestors.push(items[index].clone());
        parent = parents[index];
    }
    let global = c.global_object();
    for target in [global.clone(), doc.clone()] {
        dispatch(&target, "submit", &event, true, 1, c)?;
        if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        for ancestor in ancestors.iter().rev() {
            dispatch(ancestor, "submit", &event, true, 1, c)?;
            if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
        }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        dispatch(form, "submit", &event, true, 2, c)?;
        if !val(&event, "__orbe_immediate", c)?.to_boolean() { dispatch(form, "submit", &event, false, 2, c)?; }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        for ancestor in &ancestors {
            dispatch(ancestor, "submit", &event, false, 3, c)?;
            if val(&event, "__orbe_stopped", c)?.to_boolean() { break; }
        }
    }
    if !val(&event, "__orbe_stopped", c)?.to_boolean() {
        dispatch(doc, "submit", &event, false, 3, c)?;
        dispatch(&global, "submit", &event, false, 3, c)?;
    }
    let canceled = val(&event, "__orbe_default_prevented", c)?.to_boolean();
    finish_event(&event, c)?;
    record_submission(c, canceled)?;
    Ok(())
}

pub(super) fn install(doc: &Obj, items: &[Obj], elements: &[Element], parents: &[Option<usize>], tags: &[String], c: &mut Ctx) -> JsResult<()> {
    let factory = c.eval(Source::from_bytes(include_str!("form_data.js")))?;
    let constructor = factory.as_callable().ok_or_else(|| error("FormData unavailable"))?
        .call(&V::undefined(), &[], c)?;
    put(&c.global_object(), "FormData", constructor, c)?;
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
    for index in 0..items.len() {
        if tags[index] != "fieldset" { continue; }
        let first_legend = elements.iter().enumerate().find(|(_, child)| child.parent == Some(index)
            && child.tag.eq_ignore_ascii_case("legend")).map(|(child, _)| items[child].clone());
        put(&items[index], "__orbe_first_legend", first_legend.map_or_else(V::null, V::from), c)?;
    }
    for (index, element) in items.iter().enumerate() {
        if tags[index] == "input" && !val(element, "__orbe_checked", c)?.is_undefined() {
            put(element, "__orbe_radio_select", select_radio.clone(), c)?;
            if read_attribute(element, "type", c)?.is_some_and(|kind| kind.eq_ignore_ascii_case("radio")) {
                let group = NativeFunction::from_copy_closure_with_captures(|_, _, ((items, parents, tags), index): &(Tree, usize), c| {
                    let members = radio_group_in_tree(items, parents, tags, *index, c)?;
                    Ok(JsArray::from_iter(members.into_iter().map(|member| V::from(items[member].clone())), c).into())
                }, ((items.to_vec(), parents.to_vec(), tags.to_vec()), index));
                put(element, "__orbe_radio_group", native(c, "get radio group", group, false), c)?;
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
        let reset = NativeFunction::from_copy_closure_with_captures(|this, _, (doc, items, parents, tags, index): &(Obj, Vec<Obj>, Vec<Option<usize>>, Vec<String>, usize), c| {
            let form = this.as_object().ok_or_else(|| error("Invalid form receiver"))?;
            if !V::from(form).strict_equals(&V::from(items[*index].clone())) { return Err(error("Invalid form receiver")); }
            reset_form(doc, *index, items, parents, tags, c)?;
            Ok(V::undefined())
        }, (doc.clone(), items.to_vec(), parents.to_vec(), tags.to_vec(), index));
        put(element, "reset", native(c, "reset", reset, false), c)?;
        let request_submit = NativeFunction::from_copy_closure_with_captures(|this, args, (doc, items, parents, tags, index): &(Obj, Vec<Obj>, Vec<Option<usize>>, Vec<String>, usize), c| {
            let form = this.as_object().ok_or_else(|| error("Invalid form receiver"))?;
            if !V::from(form).strict_equals(&V::from(items[*index].clone())) { return Err(error("Invalid form receiver")); }
            let submitter = if let Some(argument) = args.first().filter(|argument| !argument.is_undefined()) {
                let button = argument.as_object().ok_or_else(|| error("Invalid submitter"))?;
                let Some(button_index) = items.iter().position(|item| V::from(item.clone()).strict_equals(argument)) else { return Err(error("Invalid submitter")); };
                let is_submit = if tags[button_index] == "button" {
                    read_attribute(&button, "type", c)?.unwrap_or_else(|| "submit".into()).eq_ignore_ascii_case("submit")
                } else if tags[button_index] == "input" {
                    matches!(input_type(&button, c)?.as_str(), "submit" | "image")
                } else { false };
                if !is_submit || owner(&items, parents, tags, button_index, c)? != Some(*index) { return Err(error("Invalid submitter")); }
                Some(button)
            } else { None };
            submit_form(doc, *index, items, parents, submitter, true, true, c)?;
            Ok(V::undefined())
        }, (doc.clone(), items.to_vec(), parents.to_vec(), tags.to_vec(), index));
        put(element, "requestSubmit", native(c, "requestSubmit", request_submit, false), c)?;
        let submit = NativeFunction::from_copy_closure_with_captures(|this, _, (doc, items, parents, _tags, index): &(Obj, Vec<Obj>, Vec<Option<usize>>, Vec<String>, usize), c| {
            let form = this.as_object().ok_or_else(|| error("Invalid form receiver"))?;
            if !V::from(form).strict_equals(&V::from(items[*index].clone())) { return Err(error("Invalid form receiver")); }
            submit_form(doc, *index, items, parents, None, false, false, c)?;
            Ok(V::undefined())
        }, (doc.clone(), items.to_vec(), parents.to_vec(), tags.to_vec(), index));
        put(element, "submit", native(c, "submit", submit, false), c)?;
    }
    Ok(())
}
