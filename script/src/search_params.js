((parse, serialize, scalar) => {
    const state = new WeakMap();
    const updates = new WeakMap();
    const requireArgs = (args, count) => {
        if (args.length < count) throw new TypeError('Not enough arguments');
    };
    const pairsOf = instance => {
        const pairs = state.get(instance);
        if (!pairs) throw new TypeError('Invalid URLSearchParams receiver');
        return pairs;
    };
    const notify = instance => {
        const update = updates.get(instance);
        if (update) update(serialize(pairsOf(instance)));
    };
    class URLSearchParams {
        constructor(init = '') {
            let pairs = [];
            if (init !== null && typeof init === 'object') {
                const iterator = init[Symbol.iterator];
                if (iterator !== undefined && iterator !== null) {
                    for (const pair of init) {
                        if (pair === null || (typeof pair !== 'object' && typeof pair !== 'function') || typeof pair[Symbol.iterator] !== 'function')
                            throw new TypeError('Expected an iterable pair');
                        const values = Array.from(pair);
                        if (values.length !== 2) throw new TypeError('Expected a pair');
                        pairs.push([scalar(values[0]), scalar(values[1])]);
                    }
                } else {
                    for (const name of Object.keys(init)) pairs.push([scalar(name), scalar(init[name])]);
                }
            } else {
                pairs = parse(scalar(init));
            }
            state.set(this, pairs);
        }
        get size() { return pairsOf(this).length; }
        append(name, value) {
            requireArgs(arguments, 2);
            pairsOf(this).push([scalar(name), scalar(value)]);
            notify(this);
        }
        delete(name, value) {
            requireArgs(arguments, 1);
            const pairs = pairsOf(this), key = scalar(name);
            const filterValue = value !== undefined, target = filterValue ? scalar(value) : '';
            for (let i = pairs.length - 1; i >= 0; i--)
                if (pairs[i][0] === key && (!filterValue || pairs[i][1] === target)) pairs.splice(i, 1);
            notify(this);
        }
        get(name) {
            requireArgs(arguments, 1);
            const key = scalar(name);
            for (const pair of pairsOf(this)) if (pair[0] === key) return pair[1];
            return null;
        }
        getAll(name) {
            requireArgs(arguments, 1);
            const key = scalar(name), values = [];
            for (const pair of pairsOf(this)) if (pair[0] === key) values.push(pair[1]);
            return values;
        }
        has(name, value) {
            requireArgs(arguments, 1);
            const key = scalar(name), filterValue = value !== undefined;
            const target = filterValue ? scalar(value) : '';
            return pairsOf(this).some(pair => pair[0] === key && (!filterValue || pair[1] === target));
        }
        set(name, value) {
            requireArgs(arguments, 2);
            const pairs = pairsOf(this), key = scalar(name), target = scalar(value);
            let first = -1;
            for (let i = 0; i < pairs.length;) {
                if (pairs[i][0] !== key) { i++; continue; }
                if (first < 0) { first = i; pairs[i][1] = target; i++; }
                else pairs.splice(i, 1);
            }
            if (first < 0) pairs.push([key, target]);
            notify(this);
        }
        sort() {
            pairsOf(this).sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
            notify(this);
        }
        forEach(callback, thisArg = undefined) {
            requireArgs(arguments, 1);
            if (typeof callback !== 'function') throw new TypeError('Callback must be callable');
            const pairs = pairsOf(this);
            for (let i = 0; i < pairs.length; i++) callback.call(thisArg, pairs[i][1], pairs[i][0], this);
        }
        *entries() {
            const pairs = pairsOf(this);
            for (let i = 0; i < pairs.length; i++) yield [pairs[i][0], pairs[i][1]];
        }
        *keys() {
            const pairs = pairsOf(this);
            for (let i = 0; i < pairs.length; i++) yield pairs[i][0];
        }
        *values() {
            const pairs = pairsOf(this);
            for (let i = 0; i < pairs.length; i++) yield pairs[i][1];
        }
        [Symbol.iterator]() { return this.entries(); }
        toString() { return serialize(pairsOf(this)); }
        get [Symbol.toStringTag]() { return 'URLSearchParams'; }
    }
    return {
        constructor: URLSearchParams,
        link(instance, update) { pairsOf(instance); updates.set(instance, update); },
        replace(instance, query) {
            const pairs = pairsOf(instance), next = parse(query);
            pairs.length = 0;
            for (const pair of next) pairs.push(pair);
        },
    };
})
