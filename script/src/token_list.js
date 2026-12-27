(list => {
    const item = list.item.bind(list);
    const isIndex = key => typeof key === 'string' && /^(0|[1-9][0-9]*)$/.test(key) && Number(key) < 4294967295;
    let proxy;
    list.values = function* () {
        for (let i = 0; i < list.length; i++) yield item(i);
    };
    list.keys = function* () {
        for (let i = 0; i < list.length; i++) yield i;
    };
    list.entries = function* () {
        for (let i = 0; i < list.length; i++) yield [i, item(i)];
    };
    list.forEach = function (callback, thisArg = undefined) {
        if (typeof callback !== 'function') throw new TypeError('Callback must be callable');
        for (let i = 0; i < list.length; i++) callback.call(thisArg, item(i), i, proxy);
    };
    list[Symbol.iterator] = list.values;
    proxy = new Proxy(list, {
        get(target, key, receiver) {
            if (isIndex(key)) return Number(key) < list.length ? item(Number(key)) : undefined;
            return Reflect.get(target, key, receiver);
        },
        set(target, key, value, receiver) {
            if (isIndex(key)) return false;
            return Reflect.set(target, key, value, receiver);
        },
        has(target, key) {
            return (isIndex(key) && Number(key) < list.length) || Reflect.has(target, key);
        },
        ownKeys(target) {
            const result = [];
            for (let i = 0; i < list.length; i++) result.push(String(i));
            return result.concat(Reflect.ownKeys(target).filter(key => !isIndex(key)));
        },
        getOwnPropertyDescriptor(target, key) {
            if (isIndex(key) && Number(key) < list.length) {
                return {value: item(Number(key)), enumerable: true, configurable: true, writable: false};
            }
            return Reflect.getOwnPropertyDescriptor(target, key);
        },
    });
    return proxy;
})
