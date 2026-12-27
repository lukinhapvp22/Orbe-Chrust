// A bounded DOM snapshot still needs live reflection between dataset and attributes.
(element => {
    const getAttribute = element.getAttribute.bind(element);
    const setAttribute = element.setAttribute.bind(element);
    const removeAttribute = element.removeAttribute.bind(element);
    const keys = Object.keys;
    const ownKeys = Reflect.ownKeys;
    const reflectGet = Reflect.get;
    const reflectSet = Reflect.set;
    const reflectHas = Reflect.has;
    const reflectDelete = Reflect.deleteProperty;
    const reflectDescriptor = Reflect.getOwnPropertyDescriptor;

    function propertyFor(attribute) {
        return attribute.slice(5).replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
    }
    function names() {
        return keys(element.__orbe_attributes)
            .filter(name => name.startsWith('data-') && !/[A-Z]/.test(name))
            .map(propertyFor);
    }
    function attributeFor(property) {
        return 'data-' + property.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
    }
    function existing(property) {
        return !/-[a-z]/.test(property) && getAttribute(attributeFor(property)) !== null;
    }
    return new Proxy({}, {
        get(target, property, receiver) {
            if (typeof property === 'string' && existing(property)) return getAttribute(attributeFor(property));
            return reflectGet(target, property, receiver);
        },
        set(target, property, value, receiver) {
            if (typeof property !== 'string') return reflectSet(target, property, value, receiver);
            if (/-[a-z]/.test(property)) throw new SyntaxError('Invalid dataset property');
            setAttribute(attributeFor(property), value);
            return true;
        },
        deleteProperty(target, property) {
            if (typeof property !== 'string') return reflectDelete(target, property);
            if (existing(property)) removeAttribute(attributeFor(property));
            return true;
        },
        has(target, property) {
            return (typeof property === 'string' && existing(property)) || reflectHas(target, property);
        },
        ownKeys(target) {
            const own = ownKeys(target);
            return names().filter(name => !own.includes(name)).concat(own);
        },
        getOwnPropertyDescriptor(target, property) {
            if (typeof property === 'string' && existing(property)) {
                return {value: getAttribute(attributeFor(property)), writable: true, enumerable: true, configurable: true};
            }
            return reflectDescriptor(target, property);
        },
    });
})
