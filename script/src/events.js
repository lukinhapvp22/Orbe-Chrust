((create, createTarget, fireAbort) => {
    const setPrototypeOf = Object.setPrototypeOf;
    const defineProperty = Object.defineProperty;
    class Event {
        constructor(type, options = undefined) {
            if (arguments.length === 0) throw new TypeError('Missing event type');
            const event = create(type, options);
            setPrototypeOf(event, new.target.prototype);
            return event;
        }
        get [Symbol.toStringTag]() { return 'Event'; }
    }
    for (const [name, value] of [['NONE', 0], ['CAPTURING_PHASE', 1], ['AT_TARGET', 2], ['BUBBLING_PHASE', 3]]) {
        defineProperty(Event, name, {value, enumerable: true});
        defineProperty(Event.prototype, name, {value, enumerable: true});
    }
    class CustomEvent extends Event {
        constructor(type, options = undefined) {
            if (arguments.length === 0) throw new TypeError('Missing event type');
            super(type, options);
            const detail = options == null || options.detail === undefined ? null : options.detail;
            defineProperty(this, 'detail', {value: detail, enumerable: true, configurable: true});
        }
        get [Symbol.toStringTag]() { return 'CustomEvent'; }
    }
    class EventTarget {
        constructor() {
            const target = createTarget();
            setPrototypeOf(target, new.target.prototype);
            return target;
        }
        get [Symbol.toStringTag]() { return 'EventTarget'; }
    }
    const exampleTarget = createTarget();
    for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent']) {
        defineProperty(EventTarget.prototype, name, {value: exampleTarget[name], writable: true, configurable: true});
    }
    const signalState = new WeakMap();
    const controllerState = new WeakMap();
    const scheduleTimeout = globalThis.setTimeout;
    const secret = {};
    const getSignal = signal => {
        const state = signalState.get(signal);
        if (!state) throw new TypeError('Invalid AbortSignal receiver');
        return state;
    };
    class AbortSignal extends EventTarget {
        constructor(token) {
            if (token !== secret) throw new TypeError('Illegal constructor');
            super();
            signalState.set(this, {aborted: false, reason: undefined});
            defineProperty(this, '__orbe_signal_brand', {value: true});
            defineProperty(this, '__orbe_abort_records', {value: []});
        }
        get aborted() { return getSignal(this).aborted; }
        get reason() { return getSignal(this).reason; }
        throwIfAborted() { const state = getSignal(this); if (state.aborted) throw state.reason; }
        static abort(reason = undefined) {
            const controller = new AbortController();
            controller.abort(reason);
            return controller.signal;
        }
        static timeout(milliseconds) {
            if (arguments.length === 0) throw new TypeError('Missing timeout');
            const value = +milliseconds;
            if (!Number.isFinite(value) || value < 0 || value > Number.MAX_SAFE_INTEGER) throw new TypeError('Invalid timeout');
            const controller = new AbortController();
            const schedule = remaining => {
                const delay = Math.min(remaining, 2147483647);
                scheduleTimeout(() => {
                    if (remaining > delay) schedule(remaining - delay);
                    else { const reason = new Error('The operation timed out'); reason.name = 'TimeoutError'; controller.abort(reason); }
                }, delay);
            };
            schedule(Math.trunc(value));
            return controller.signal;
        }
        get [Symbol.toStringTag]() { return 'AbortSignal'; }
    }
    class AbortController {
        constructor() { controllerState.set(this, new AbortSignal(secret)); }
        get signal() {
            const signal = controllerState.get(this);
            if (!signal) throw new TypeError('Invalid AbortController receiver');
            return signal;
        }
        abort(reason = undefined) {
            const signal = controllerState.get(this);
            if (!signal) throw new TypeError('Invalid AbortController receiver');
            const state = getSignal(signal);
            if (state.aborted) return;
            if (reason === undefined) { reason = new Error('This operation was aborted'); reason.name = 'AbortError'; }
            state.aborted = true;
            state.reason = reason;
            for (const record of signal.__orbe_abort_records) record.removed = true;
            signal.__orbe_abort_records.length = 0;
            fireAbort(signal);
        }
        get [Symbol.toStringTag]() { return 'AbortController'; }
    }
    return {Event, CustomEvent, EventTarget, AbortController, AbortSignal};
})
