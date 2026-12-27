// Synchronous subset of the WebAssembly JS interface.
// No imported functions, system interface, network, or filesystem.
use super::*;
use std::cell::RefCell;
use wasmi::{
    core::ValType, Config, Engine, Func, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    Val,
};

struct Instance {
    store: Store<StoreLimits>,
    exports: Vec<(String, Func)>,
}
thread_local! {
 static MODULES:RefCell<Vec<Module>>=const{RefCell::new(Vec::new())};
 static INSTANCES:RefCell<Vec<Instance>>=const{RefCell::new(Vec::new())};
}
fn bytes(args: &[V], c: &mut Ctx) -> JsResult<Vec<u8>> {
    let data = args
        .first()
        .and_then(V::as_object)
        .ok_or_else(|| error("Use Uint8Array"))?;
    let n = val(&data, "length", c)?.to_length(c)?;
    if !(8..=524288).contains(&n) {
        return Err(error("Tamanho de módulo inválido"));
    }
    (0..n as u32)
        .map(|i| data.get(i, c)?.to_u32(c).map(|v| v as u8))
        .collect()
}
fn compile(bytes: Vec<u8>) -> JsResult<Module> {
    let mut cfg = Config::default();
    cfg.consume_fuel(true);
    let engine = Engine::new(&cfg);
    Module::new(&engine, bytes).map_err(|_| error("WebAssembly inválido"))
}
fn module(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let module = compile(bytes(args, c)?)?;
    let slot = MODULES.with_borrow_mut(|list| {
        if list.len() >= 8 {
            return Err(error("Limite de módulos"));
        }
        list.push(module);
        Ok((list.len() - 1) as u32)
    })?;
    let result = obj(c);
    put(&result, "__orbe_module", slot, c)?;
    Ok(result.into())
}
fn instance(_: &V, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let o = args
        .first()
        .and_then(V::as_object)
        .ok_or_else(|| error("Módulo ausente"))?;
    let idx = val(&o, "__orbe_module", c)?
        .as_number()
        .ok_or_else(|| error("Módulo ausente"))? as usize;
    let module = MODULES
        .with_borrow(|list| list.get(idx).cloned())
        .ok_or_else(|| error("Módulo inválido"))?;
    if INSTANCES.with_borrow(|items| items.len()) >= 8 {
        return Err(error("Limite de instâncias"));
    }
    let engine = module.engine();
    let mut store = Store::new(
        engine,
        StoreLimitsBuilder::new()
            .memory_size(8 * 1024 * 1024)
            .table_elements(4096)
            .memories(1)
            .tables(1)
            .instances(1)
            .build(),
    );
    store.limiter(|s| s);
    store
        .set_fuel(2_000_000)
        .map_err(|_| error("Limite de execução"))?;
    let inst = Linker::new(engine)
        .instantiate(&mut store, &module)
        .and_then(|i| i.start(&mut store))
        .map_err(|_| error("Módulo não suportado ou com importações"))?;
    let exports: Vec<_> = inst
        .exports(&store)
        .filter_map(|e| {
            let name = e.name().to_string();
            e.into_func().map(|f| (name, f))
        })
        .take(128)
        .collect();
    let names: Vec<_> = exports.iter().map(|(s, _)| s.clone()).collect();
    let slot = INSTANCES.with_borrow_mut(|items| {
        items.push(Instance { store, exports });
        items.len() - 1
    });
    let table = Obj::with_null_proto();
    for (index, name) in names.into_iter().enumerate() {
        let f = NativeFunction::from_copy_closure(move |_, args, c| invoke(slot, index, args, c));
        put(&table, &name, native(c, &name, f, false), c)?
    }
    let out = obj(c);
    put(&out, "exports", table, c)?;
    Ok(out.into())
}
fn invoke(slot: usize, index: usize, args: &[V], c: &mut Ctx) -> JsResult<V> {
    let (f, ty) = INSTANCES.with_borrow(|items| {
        let i = &items[slot];
        let f = i.exports[index].1;
        (f, f.ty(&i.store))
    });
    if ty.results().len() > 1 || ty.params().len() > 32 {
        return Err(error("Assinatura não suportada"));
    }
    let mut params = vec![];
    for (j, t) in ty.params().iter().enumerate() {
        let arg = args.get(j).cloned().unwrap_or_default();
        params.push(match t {
            ValType::I32 => Val::I32(arg.to_i32(c)?),
            ValType::F32 => Val::F32((arg.to_number(c)? as f32).into()),
            ValType::F64 => Val::F64(arg.to_number(c)?.into()),
            _ => return Err(error("Tipo não suportado")),
        })
    }
    let mut results = ty
        .results()
        .iter()
        .copied()
        .map(Val::default)
        .collect::<Vec<_>>();
    INSTANCES
        .with_borrow_mut(|items| f.call(&mut items[slot].store, &params, &mut results))
        .map_err(|_| error("Falha no WebAssembly"))?;
    match results.first() {
        None => Ok(V::undefined()),
        Some(Val::I32(n)) => Ok((*n).into()),
        Some(Val::F32(n)) => Ok((f32::from(*n) as f64).into()),
        Some(Val::F64(n)) => Ok(f64::from(*n).into()),
        _ => Err(error("Tipo não suportado")),
    }
}
pub fn install(c: &mut Ctx, global: &Obj) -> JsResult<()> {
    let wasm = obj(c);
    put(
        &wasm,
        "Module",
        native(c, "Module", NativeFunction::from_fn_ptr(module), true),
        c,
    )?;
    put(
        &wasm,
        "Instance",
        native(c, "Instance", NativeFunction::from_fn_ptr(instance), true),
        c,
    )?;
    put(
        &wasm,
        "validate",
        native(
            c,
            "validate",
            NativeFunction::from_copy_closure(|_, args, c| {
                Ok(bytes(args, c).and_then(compile).is_ok().into())
            }),
            false,
        ),
        c,
    )?;
    put(global, "WebAssembly", wasm, c)
}
