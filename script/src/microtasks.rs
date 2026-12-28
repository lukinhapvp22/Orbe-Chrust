use super::*;
use boa_engine::job::PromiseJob;

pub(super) fn install(c: &mut Ctx, global: &Obj) -> JsResult<()> {
    put(global, "__orbe_microtask_errors", 0, c)?;
    let queue = NativeFunction::from_copy_closure(|_, args, c| {
        let callback = args.first().and_then(V::as_callable).ok_or_else(|| error("Microtask callback must be a function"))?;
        let realm = c.realm().clone();
        c.enqueue_job(PromiseJob::with_realm(move |c| {
            if callback.call(&V::undefined(), &[], c).is_err() {
                let global = c.global_object();
                let errors = val(&global, "__orbe_microtask_errors", c)?.to_u32(c)?;
                put(&global, "__orbe_microtask_errors", errors.saturating_add(1), c)?;
            }
            Ok(V::undefined())
        }, realm).into());
        Ok(V::undefined())
    });
    put(global, "queueMicrotask", native(c, "queueMicrotask", queue, false), c)
}

pub(super) fn take_errors(c: &mut Ctx) -> JsResult<usize> {
    let global = c.global_object();
    let errors = val(&global, "__orbe_microtask_errors", c)?.to_u32(c)?;
    put(&global, "__orbe_microtask_errors", 0, c)?;
    Ok(errors as usize)
}
