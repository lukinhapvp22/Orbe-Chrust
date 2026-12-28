((now, global) => {
    const timers = new Map();
    const frameCallbacks = new Map();
    const frameTimer = Symbol('animation frame timer');
    let nextId = 1;
    let nextFrameId = 1;
    function schedule(repeating, callback, delay, args) {
        if (typeof callback !== 'function') throw new TypeError('Timer callback must be a function');
        if (timers.size >= 256) throw new RangeError('Too many timers');
        delay = Math.max(4, delay | 0);
        let id = nextId;
        while (timers.has(id)) id = id === 2147483647 ? 1 : id + 1;
        nextId = id === 2147483647 ? 1 : id + 1;
        timers.set(id, {callback, args, delay, repeating, due: now() + delay});
        return id;
    }
    global.setTimeout = function (callback, delay = 0, ...args) { return schedule(false, callback, delay, args); };
    global.setInterval = function (callback, delay = 0, ...args) { return schedule(true, callback, delay, args); };
    global.clearTimeout = global.clearInterval = function (id = 0) { timers.delete(id | 0); };
    function scheduleFrame() {
        if (frameCallbacks.size !== 0 && !timers.has(frameTimer)) {
            timers.set(frameTimer, {callback: fireFrame, args: [], delay: 16, repeating: false, due: now() + 16});
        }
    }
    function fireFrame() {
        const timestamp = now();
        const ids = [...frameCallbacks.keys()];
        for (const id of ids) {
            const callback = frameCallbacks.get(id);
            if (callback === undefined) continue;
            frameCallbacks.delete(id);
            try { Reflect.apply(callback, global, [timestamp]); }
            catch (_) {
                const errors = global.__orbe_microtask_errors;
                if (typeof errors === 'number') global.__orbe_microtask_errors = errors + 1;
            }
        }
        scheduleFrame();
    }
    global.requestAnimationFrame = function (callback) {
        if (typeof callback !== 'function') throw new TypeError('Animation frame callback must be a function');
        if (frameCallbacks.size >= 256) throw new RangeError('Too many animation frame callbacks');
        let id = nextFrameId;
        while (frameCallbacks.has(id)) id = id === 2147483647 ? 1 : id + 1;
        nextFrameId = id === 2147483647 ? 1 : id + 1;
        frameCallbacks.set(id, callback);
        scheduleFrame();
        return id;
    };
    global.cancelAnimationFrame = function (id = 0) {
        frameCallbacks.delete(id | 0);
        if (frameCallbacks.size === 0) timers.delete(frameTimer);
    };
    function nextDelay() {
        let due = Infinity;
        for (const timer of timers.values()) if (timer.due < due) due = timer.due;
        return due === Infinity ? null : Math.max(0, Math.ceil(due - now()));
    }
    function runOne() {
        const current = now();
        let selectedId = 0, selected = null;
        for (const [id, timer] of timers) {
            if (timer.due <= current && (selected === null || timer.due < selected.due)) { selectedId = id; selected = timer; }
        }
        if (selected === null) return;
        if (selected.repeating) selected.due = current + selected.delay;
        else timers.delete(selectedId);
        Reflect.apply(selected.callback, global, selected.args);
    }
    return {nextDelay, runOne};
})
