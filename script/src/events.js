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
    const exceptionState = new WeakMap();
    const exceptionCodes = [
        ['INDEX_SIZE_ERR', 'IndexSizeError'], ['DOMSTRING_SIZE_ERR', 'DOMStringSizeError'],
        ['HIERARCHY_REQUEST_ERR', 'HierarchyRequestError'], ['WRONG_DOCUMENT_ERR', 'WrongDocumentError'],
        ['INVALID_CHARACTER_ERR', 'InvalidCharacterError'], ['NO_DATA_ALLOWED_ERR', 'NoDataAllowedError'],
        ['NO_MODIFICATION_ALLOWED_ERR', 'NoModificationAllowedError'], ['NOT_FOUND_ERR', 'NotFoundError'],
        ['NOT_SUPPORTED_ERR', 'NotSupportedError'], ['INUSE_ATTRIBUTE_ERR', 'InUseAttributeError'],
        ['INVALID_STATE_ERR', 'InvalidStateError'], ['SYNTAX_ERR', 'SyntaxError'],
        ['INVALID_MODIFICATION_ERR', 'InvalidModificationError'], ['NAMESPACE_ERR', 'NamespaceError'],
        ['INVALID_ACCESS_ERR', 'InvalidAccessError'], ['VALIDATION_ERR', 'ValidationError'],
        ['TYPE_MISMATCH_ERR', 'TypeMismatchError'], ['SECURITY_ERR', 'SecurityError'],
        ['NETWORK_ERR', 'NetworkError'], ['ABORT_ERR', 'AbortError'], ['URL_MISMATCH_ERR', 'URLMismatchError'],
        ['QUOTA_EXCEEDED_ERR', 'QuotaExceededError'], ['TIMEOUT_ERR', 'TimeoutError'],
        ['INVALID_NODE_TYPE_ERR', 'InvalidNodeTypeError'], ['DATA_CLONE_ERR', 'DataCloneError'],
    ];
    const getException = exception => {
        const state = exceptionState.get(exception);
        if (!state) throw new TypeError('Invalid DOMException receiver');
        return state;
    };
    class DOMException extends Error {
        constructor(message = '', name = 'Error') {
            super();
            exceptionState.set(this, {message: '' + message, name: '' + name});
        }
        get name() { return getException(this).name; }
        get message() { return getException(this).message; }
        get code() {
            const index = exceptionCodes.findIndex(([, name]) => name === getException(this).name);
            return index < 0 || index === 1 || index === 5 || index === 15 ? 0 : index + 1;
        }
        get [Symbol.toStringTag]() { return 'DOMException'; }
    }
    for (let index = 0; index < exceptionCodes.length; index++) {
        const name = exceptionCodes[index][0], value = index + 1;
        defineProperty(DOMException, name, {value, enumerable: true});
        defineProperty(DOMException.prototype, name, {value, enumerable: true});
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
    function abortSignal(signal, reason) {
        const initial = getSignal(signal);
        if (initial.aborted) return;
        initial.aborted = true;
        initial.reason = reason;
        const affected = [signal];
        for (let index = 0; index < affected.length; index++) {
            const state = getSignal(affected[index]);
            for (const dependent of state.dependents) {
                const next = getSignal(dependent);
                if (!next.aborted) {
                    next.aborted = true;
                    next.reason = reason;
                    affected.push(dependent);
                }
            }
        }
        for (const current of affected) {
            const state = getSignal(current);
            for (const source of state.sources) {
                const dependents = getSignal(source).dependents;
                const index = dependents.indexOf(current);
                if (index >= 0) dependents.splice(index, 1);
            }
            state.sources.length = 0;
            state.dependents.length = 0;
        }
        for (const current of affected) {
            for (const record of current.__orbe_abort_records) record.removed = true;
            current.__orbe_abort_records.length = 0;
            fireAbort(current);
        }
    }
    class AbortSignal extends EventTarget {
        constructor(token) {
            if (token !== secret) throw new TypeError('Illegal constructor');
            super();
            signalState.set(this, {aborted: false, reason: undefined, sources: [], dependents: []});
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
        static any(signals) {
            if (arguments.length === 0 || signals == null || typeof signals[Symbol.iterator] !== 'function') throw new TypeError('Expected iterable signals');
            const sources = Array.from(signals);
            for (const source of sources) getSignal(source);
            const result = new AbortSignal(secret);
            for (const source of sources) {
                const state = getSignal(source);
                if (state.aborted) { abortSignal(result, state.reason); return result; }
            }
            const unique = [...new Set(sources)];
            for (const source of unique) if (getSignal(source).dependents.length >= 4096) throw new RangeError('Too many dependent signals');
            for (const source of unique) {
                getSignal(source).dependents.push(result);
                getSignal(result).sources.push(source);
            }
            return result;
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
                    else controller.abort(new DOMException('The operation timed out', 'TimeoutError'));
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
            if (reason === undefined) reason = new DOMException('This operation was aborted', 'AbortError');
            abortSignal(signal, reason);
        }
        get [Symbol.toStringTag]() { return 'AbortController'; }
    }
    return {Event, CustomEvent, EventTarget, AbortController, AbortSignal, DOMException};
})
