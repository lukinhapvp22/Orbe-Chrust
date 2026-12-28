use super::*;
use std::sync::OnceLock;
use std::time::Instant;

fn now(_: &V, _: &[V], _: &mut Ctx) -> JsResult<V> {
    static START: OnceLock<Instant> = OnceLock::new();
    Ok(V::new(START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0))
}

pub(super) fn install(c: &mut Ctx, global: &Obj) -> JsResult<Obj> {
    let factory = c.eval(Source::from_bytes(include_str!("timers.js")))?;
    factory.as_callable().ok_or_else(|| error("Timers unavailable"))?
        .call(&V::undefined(), &[native(c, "now", NativeFunction::from_fn_ptr(now), false), global.clone().into()], c)?
        .as_object().ok_or_else(|| error("Timers unavailable"))
}

pub(super) fn next_delay(timers: &Obj, c: &mut Ctx) -> JsResult<Option<u64>> {
    let method = val(timers, "nextDelay", c)?;
    let result = method.as_callable().ok_or_else(|| error("Timers unavailable"))?.call(&timers.clone().into(), &[], c)?;
    if result.is_null_or_undefined() { Ok(None) } else { Ok(Some(result.to_u32(c)? as u64)) }
}

pub(super) fn run_one(timers: &Obj, c: &mut Ctx) -> JsResult<()> {
    let method = val(timers, "runOne", c)?;
    method.as_callable().ok_or_else(|| error("Timers unavailable"))?.call(&timers.clone().into(), &[], c)?;
    Ok(())
}
