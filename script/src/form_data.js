(() => {
    const state = new WeakMap();
    const getEntries = value => {
        const entries = state.get(value);
        if (!entries) throw new TypeError('Invalid FormData receiver');
        return entries;
    };
    const string = value => '' + value;
    function disabled(control) {
        if (control.disabled) return true;
        for (let parent = control.parentElement; parent; parent = parent.parentElement) {
            if (parent.tagName !== 'FIELDSET' || !parent.disabled) continue;
            const legend = parent.__orbe_first_legend;
            let inside = false;
            for (let node = control; node; node = node.parentElement) {
                if (node === legend) { inside = true; break; }
                if (node === parent) break;
            }
            if (!inside) return true;
        }
        return false;
    }
    class FormData {
        constructor(form = undefined, submitter = undefined) {
            const entries = [];
            state.set(this, entries);
            if (form === undefined) return;
            if (form === null || form.tagName !== 'FORM' || !form.elements || typeof form.elements[Symbol.iterator] !== 'function') {
                throw new TypeError('Expected a form element');
            }
            if (submitter !== undefined && submitter !== null) {
                const type = (submitter.getAttribute('type') || '').toLowerCase();
                const valid = submitter.form === form &&
                    ((submitter.tagName === 'BUTTON' && (!type || type === 'submit')) ||
                    (submitter.tagName === 'INPUT' && ['submit', 'image'].includes(type)));
                if (!valid) throw new TypeError('Invalid submitter');
            }
            for (const control of form.elements) {
                const tag = control.tagName;
                if (!['INPUT', 'SELECT', 'TEXTAREA', 'BUTTON'].includes(tag) || disabled(control)) continue;
                const name = control.name;
                if (!name) continue;
                if (tag === 'BUTTON') {
                    if (control !== submitter) continue;
                    entries.push([name, string(control.value)]);
                    continue;
                }
                if (tag === 'INPUT') {
                    const type = (control.getAttribute('type') || 'text').toLowerCase();
                    if (['button', 'reset', 'submit', 'image'].includes(type)) {
                        if (control === submitter && type !== 'image') entries.push([name, string(control.value)]);
                        continue;
                    }
                    if ((type === 'checkbox' || type === 'radio') && !control.checked) continue;
                }
                entries.push([name, string(control.value)]);
            }
        }
        append(name, value) { getEntries(this).push([string(name), string(value)]); }
        delete(name) {
            name = string(name);
            const entries = getEntries(this);
            for (let index = entries.length - 1; index >= 0; index--) if (entries[index][0] === name) entries.splice(index, 1);
        }
        get(name) { name = string(name); return getEntries(this).find(entry => entry[0] === name)?.[1] ?? null; }
        getAll(name) { name = string(name); return getEntries(this).filter(entry => entry[0] === name).map(entry => entry[1]); }
        has(name) { name = string(name); return getEntries(this).some(entry => entry[0] === name); }
        set(name, value) {
            name = string(name); value = string(value);
            const entries = getEntries(this), first = entries.findIndex(entry => entry[0] === name);
            if (first < 0) { entries.push([name, value]); return; }
            entries[first][1] = value;
            for (let index = entries.length - 1; index > first; index--) if (entries[index][0] === name) entries.splice(index, 1);
        }
        entries() { return getEntries(this).map(entry => [...entry])[Symbol.iterator](); }
        keys() { return getEntries(this).map(entry => entry[0])[Symbol.iterator](); }
        values() { return getEntries(this).map(entry => entry[1])[Symbol.iterator](); }
        forEach(callback, thisArg = undefined) {
            if (typeof callback !== 'function') throw new TypeError('Expected callback');
            for (const [name, value] of getEntries(this)) callback.call(thisArg, value, name, this);
        }
        [Symbol.iterator]() { return this.entries(); }
        get [Symbol.toStringTag]() { return 'FormData'; }
    }
    return FormData;
})
