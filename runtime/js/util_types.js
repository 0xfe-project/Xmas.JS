// node:util/types: the predicates Node keeps here, answered from what JS can see.
//
// Two of them cannot be answered at all, and say so instead of guessing:
//   isProxy            - a proxy is indistinguishable from its target once it exists.
//   isModuleNamespaceObject - a namespace object has no brand a script can read.
// Both return false. That is the wrong answer for a proxy and a namespace object, so do not use
// either to decide whether something is safe; the checks that matter (typeof, instanceof,
// Object.prototype.toString) are not fooled by construction.

(function (global) {
  'use strict';

  const tag = (value) => Object.prototype.toString.call(value);
  const isObjectLike = (value) => value !== null && (typeof value === 'object' || typeof value === 'function');

  function isDate(value) { return tag(value) === '[object Date]'; }
  function isRegExp(value) { return tag(value) === '[object RegExp]'; }
  function isMap(value) { return tag(value) === '[object Map]'; }
  function isSet(value) { return tag(value) === '[object Set]'; }
  function isWeakMap(value) { return tag(value) === '[object WeakMap]'; }
  function isWeakSet(value) { return tag(value) === '[object WeakSet]'; }
  function isPromise(value) { return tag(value) === '[object Promise]'; }
  function isArgumentsObject(value) { return tag(value) === '[object Arguments]'; }
  function isArrayBuffer(value) { return tag(value) === '[object ArrayBuffer]'; }
  function isSharedArrayBuffer(value) { return tag(value) === '[object SharedArrayBuffer]'; }
  function isDataView(value) { return isObjectLike(value) && ArrayBuffer.isView(value) && tag(value) === '[object DataView]'; }

  function isAnyArrayBuffer(value) { return isArrayBuffer(value) || isSharedArrayBuffer(value); }
  function isArrayBufferView(value) { return isObjectLike(value) && ArrayBuffer.isView(value); }
  function isTypedArray(value) { return isArrayBufferView(value) && !isDataView(value); }

  const TYPED = {
    isInt8Array: Int8Array,
    isUint8Array: Uint8Array,
    isUint8ClampedArray: Uint8ClampedArray,
    isInt16Array: Int16Array,
    isUint16Array: Uint16Array,
    isInt32Array: Int32Array,
    isUint32Array: Uint32Array,
    isFloat32Array: Float32Array,
    isFloat64Array: Float64Array,
    isBigInt64Array: typeof BigInt64Array === 'undefined' ? null : BigInt64Array,
    isBigUint64Array: typeof BigUint64Array === 'undefined' ? null : BigUint64Array,
  };

  const api = {
    isDate, isRegExp, isMap, isSet, isWeakMap, isWeakSet, isPromise, isArgumentsObject,
    isArrayBuffer, isSharedArrayBuffer, isDataView, isAnyArrayBuffer, isArrayBufferView, isTypedArray,
    isNativeError: (value) => value instanceof Error,
    isBoxedPrimitive: (value) =>
      tag(value) === '[object Number]' || tag(value) === '[object String]' ||
      tag(value) === '[object Boolean]' || tag(value) === '[object Symbol]' ||
      tag(value) === '[object BigInt]',
    isNumberObject: (value) => tag(value) === '[object Number]',
    isStringObject: (value) => tag(value) === '[object String]',
    isBooleanObject: (value) => tag(value) === '[object Boolean]',
    isSymbolObject: (value) => tag(value) === '[object Symbol]',
    isBigIntObject: (value) => tag(value) === '[object BigInt]',
    isGeneratorObject: (value) => tag(value) === '[object Generator]',
    isAsyncFunction: (value) => tag(value) === '[object AsyncFunction]',
    isGeneratorFunction: (value) => tag(value) === '[object GeneratorFunction]',
    isExternal: () => false,
    isProxy: () => false,
    isModuleNamespaceObject: () => false,
    isMapIterator: (value) => tag(value) === '[object Map Iterator]',
    isSetIterator: (value) => tag(value) === '[object Set Iterator]',
    isKeyObject: (value) => isObjectLike(value) && value.constructor && value.constructor.name === 'KeyObject',
    isCryptoKey: (value) => isObjectLike(value) && typeof globalThis.CryptoKey === 'function' && value instanceof globalThis.CryptoKey,
  };

  for (const name of Object.keys(TYPED)) {
    const ctor = TYPED[name];
    api[name] = ctor === null ? () => false : (value) => typeof ctor === 'function' && value instanceof ctor;
  }

  api.default = api;
  global.__util_types_module = api;
})(globalThis);
