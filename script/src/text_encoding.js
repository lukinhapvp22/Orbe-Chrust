((canonicalEncoding, encode, encodeInto, decode) => {
    class TextEncoder {
        get encoding() { return 'utf-8'; }
        encode(input = '') { return encode(input); }
        encodeInto(input, destination) {
            if (!(destination instanceof Uint8Array)) throw new TypeError('Expected Uint8Array');
            return encodeInto(input, destination);
        }
        get [Symbol.toStringTag]() { return 'TextEncoder'; }
    }
    const decoderState = new WeakMap();
    const getDecoderState = receiver => {
        const state = decoderState.get(receiver);
        if (!state) throw new TypeError('Invalid TextDecoder receiver');
        return state;
    };
    class TextDecoder {
        constructor(label = 'utf-8', options = undefined) {
            const encoding = canonicalEncoding(label);
            const fatal = options == null ? false : Boolean(options.fatal);
            const ignoreBOM = options == null ? false : Boolean(options.ignoreBOM);
            decoderState.set(this, {encoding, fatal, ignoreBOM});
        }
        get encoding() { return getDecoderState(this).encoding; }
        get fatal() { return getDecoderState(this).fatal; }
        get ignoreBOM() { return getDecoderState(this).ignoreBOM; }
        decode(input = undefined) {
            const state = getDecoderState(this);
            let bytes;
            if (input === undefined) bytes = new Uint8Array(0);
            else if (input instanceof ArrayBuffer) bytes = new Uint8Array(input);
            else if (ArrayBuffer.isView(input)) bytes = new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
            else throw new TypeError('Expected BufferSource');
            return decode(state.encoding, state.fatal, state.ignoreBOM, bytes);
        }
        get [Symbol.toStringTag]() { return 'TextDecoder'; }
    }
    return {TextEncoder, TextDecoder};
})
