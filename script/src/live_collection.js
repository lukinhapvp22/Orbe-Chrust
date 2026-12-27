((find, htmlCollection) => {
    const target = {};
    const indexKey = key => typeof key === 'string' && /^(0|[1-9][0-9]*)$/.test(key) && Number(key) < 4294967295;
    let proxy;
    const item = function (index) {
        if (arguments.length === 0) throw new TypeError('Missing index');
        return find()[index >>> 0] ?? null;
    };
    const namedItem = function (name) {
        if (arguments.length === 0) throw new TypeError('Missing name');
        name = '' + name;
        if (!name) return null;
        return find().find(element => element.id === name || element.getAttribute('name') === name) ?? null;
    };
    const values = function* () {
        for (let i = 0; i < proxy.length; i++) yield proxy.item(i);
    };
    const keys = function* () {
        for (let i = 0; i < proxy.length; i++) yield i;
    };
    const entries = function* () {
        for (let i = 0; i < proxy.length; i++) yield [i, proxy.item(i)];
    };
    const forEach = function (callback, thisArg = undefined) {
        if (typeof callback !== 'function') throw new TypeError('Callback must be callable');
        for (let i = 0; i < proxy.length; i++) callback.call(thisArg, proxy.item(i), i, proxy);
    };
    const method = value => ({value, writable: true, configurable: true});
    Object.defineProperties(target, {
        length: {get: () => find().length, configurable: true},
        item: method(item),
        [Symbol.iterator]: method(values),
        [Symbol.toStringTag]: {value: htmlCollection ? 'HTMLCollection' : 'NodeList', configurable: true},
    });
    if (htmlCollection) Object.defineProperty(target, 'namedItem', method(namedItem));
    else Object.defineProperties(target, {values: method(values), keys: method(keys), entries: method(entries), forEach: method(forEach)});
    proxy = new Proxy(target, {
        get(target, key, receiver) {
            if (indexKey(key)) return find()[Number(key)];
            if (htmlCollection && typeof key === 'string' && !(key in target)) return namedItem(key) ?? undefined;
            return Reflect.get(target, key, receiver);
        },
        set(target, key, value, receiver) {
            if (indexKey(key)) return false;
            return Reflect.set(target, key, value, receiver);
        },
        has(target, key) {
            return (indexKey(key) && Number(key) < find().length) ||
                (htmlCollection && typeof key === 'string' && namedItem(key) !== null) || Reflect.has(target, key);
        },
        ownKeys(target) {
            const result = find().map((_, index) => String(index));
            return result.concat(Reflect.ownKeys(target).filter(key => !indexKey(key)));
        },
        getOwnPropertyDescriptor(target, key) {
            if (indexKey(key)) {
                const element = find()[Number(key)];
                if (element !== undefined) return {value: element, writable: false, configurable: true, enumerable: true};
            }
            return Reflect.getOwnPropertyDescriptor(target, key);
        },
    });
    return proxy;
})
