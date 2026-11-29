// node:querystring: the older half of URL form encoding, as Node spells it.
//
// parse returns an object with no prototype (Node's own choice: a key named __proto__ is data, not
// an assignment). A repeated key becomes an array. Every escape goes through encodeURIComponent /
// decodeURIComponent, and decode maps + to a space, which is the whole difference from URLSearchParams.

(function (global) {
  'use strict';

  const MAX_KEYS = 1000;

  function decodePart(text) {
    try {
      return decodeURIComponent(text);
    } catch (error) {
      return text;
    }
  }

  function defaultDecode(text) {
    return decodePart(text.replace(/\+/g, ' '));
  }

  function parse(input, sep, eq, options) {
    const out = Object.create(null);
    if (typeof input !== 'string' || input.length === 0) return out;
    const separator = sep === undefined ? '&' : String(sep);
    const equals = eq === undefined ? '=' : String(eq);
    const settings = options || {};
    const decode = typeof settings.decodeURIComponent === 'function' ? settings.decodeURIComponent : defaultDecode;
    const maxKeys = settings.maxKeys === undefined ? MAX_KEYS : Number(settings.maxKeys);
    let seen = 0;
    for (const field of input.split(separator)) {
      if (maxKeys > 0 && seen >= maxKeys) break;
      if (field === '') continue;
      const cut = field.indexOf(equals);
      const name = cut === -1 ? field : field.slice(0, cut);
      const value = cut === -1 ? '' : field.slice(cut + equals.length);
      const key = decode(name);
      const text = decode(value);
      if (out[key] === undefined) out[key] = text;
      else if (Array.isArray(out[key])) out[key].push(text);
      else out[key] = [out[key], text];
      seen += 1;
    }
    return out;
  }

  function defaultEncode(text) {
    return encodeURIComponent(text);
  }

  function stringify(input, sep, eq, options) {
    const separator = sep === undefined ? '&' : String(sep);
    const equals = eq === undefined ? '=' : String(eq);
    const settings = options || {};
    const encode = typeof settings.encodeURIComponent === 'function' ? settings.encodeURIComponent : defaultEncode;
    if (input === null || typeof input !== 'object') return '';
    const parts = [];
    for (const key of Object.keys(input)) {
      const name = encode(String(key));
      const value = input[key];
      if (Array.isArray(value)) {
        for (const item of value) parts.push(name + equals + encode(primitive(item)));
      } else if (value !== null && typeof value === 'object') {
        // Node writes the key with an empty value for anything that is not a primitive.
        parts.push(name + equals);
      } else {
        parts.push(name + equals + encode(primitive(value)));
      }
    }
    return parts.join(separator);
  }

  function primitive(value) {
    return value === null || value === undefined ? '' : String(value);
  }

  const api = {
    parse,
    stringify,
    // The two Node also exposes, spelled the same way, with the same fallback on bad input.
    escape: defaultEncode,
    unescape: decodePart,
    // Node's own name for the decode step; kept because callers pass it as an option.
    decode: defaultDecode,
    encode: defaultEncode,
  };
  api.default = api;
  global.__querystring_module = api;
})(globalThis);
