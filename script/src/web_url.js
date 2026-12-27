((parse, components, setComponent, tryParse, paramsApi) => {
    const state = new WeakMap();
    const Params = paramsApi.constructor;
    const getState = instance => {
        const item = state.get(instance);
        if (!item) throw new TypeError('Invalid URL receiver');
        return item;
    };
    const get = (instance, key) => components(getState(instance).href)[key];
    const set = (instance, key, value) => {
        const item = getState(instance);
        item.href = setComponent(item.href, key, value);
        if (key === 'href' || key === 'search') paramsApi.replace(item.params, components(item.href).search);
    };
    return class URL {
        static canParse(url, base = undefined) {
            if (arguments.length === 0) throw new TypeError('Missing URL');
            return tryParse(url, base) !== null;
        }
        static parse(url, base = undefined) {
            if (arguments.length === 0) throw new TypeError('Missing URL');
            const href = tryParse(url, base);
            return href === null ? null : new URL(href);
        }
        constructor(url, base = undefined) {
            if (arguments.length === 0) throw new TypeError('Missing URL');
            const href = parse(url, base);
            const item = {href, params: new Params(components(href).search)};
            state.set(this, item);
            paramsApi.link(item.params, query => { item.href = setComponent(item.href, 'search', query); });
        }
        get href() { return get(this, 'href'); } set href(value) { set(this, 'href', value); }
        get origin() { return get(this, 'origin'); }
        get protocol() { return get(this, 'protocol'); } set protocol(value) { set(this, 'protocol', value); }
        get username() { return get(this, 'username'); } set username(value) { set(this, 'username', value); }
        get password() { return get(this, 'password'); } set password(value) { set(this, 'password', value); }
        get host() { return get(this, 'host'); } set host(value) { set(this, 'host', value); }
        get hostname() { return get(this, 'hostname'); } set hostname(value) { set(this, 'hostname', value); }
        get port() { return get(this, 'port'); } set port(value) { set(this, 'port', value); }
        get pathname() { return get(this, 'pathname'); } set pathname(value) { set(this, 'pathname', value); }
        get search() { return get(this, 'search'); } set search(value) { set(this, 'search', value); }
        get searchParams() { return getState(this).params; }
        get hash() { return get(this, 'hash'); } set hash(value) { set(this, 'hash', value); }
        toString() { return get(this, 'href'); }
        toJSON() { return get(this, 'href'); }
        get [Symbol.toStringTag]() { return 'URL'; }
    };
})
