(function () {
  // xmas:semver — Bun.semver-compatible API for version comparison.
  // The native __semver_order(a, b) returns -1 | 0 | 1 for ordering.

  const order = (a, b) => {
    if (typeof a !== 'string' || typeof b !== 'string') {
      throw new TypeError('semver.order: both arguments must be strings');
    }
    return __semver_order(a, b);
  };

  const module = { order, default: { order } };
  globalThis.__semver_module = module;
})();
