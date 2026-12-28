(create => {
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
    return {Event, CustomEvent};
})
