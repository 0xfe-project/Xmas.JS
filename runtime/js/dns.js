(function () {
  // node:dns: the promise surface, over the platform resolver.
  //
  // Every answer comes from the same host call, which returns the resolver's whole list with each
  // address's family. What Node's callers expect of that list is shaped here:
  //   lookup(host)                 -> { address, family }
  //   lookup(host, { all: true })  -> [{ address, family }, ...]
  //   resolve(host, "A"|"AAAA")    -> ["1.2.3.4", ...]
  //   resolve4(host) / resolve6(host)
  //
  // What is not here: MX, TXT, SRV, CNAME, NAPTR and reverse lookups. std's resolver answers name to
  // address and nothing else, and a record type this layer cannot ask for is reported as such rather
  // than answered with something that looks right.

  function failure(hostname, code, detail) {
    const error = new Error(detail || "getaddrinfo " + code + " " + hostname);
    error.code = code;
    error.hostname = hostname;
    error.syscall = "getaddrinfo";
    return error;
  }

  function settingsOf(options) {
    if (typeof options === "number") return { family: options };
    if (options === null || typeof options !== "object") return {};
    return options;
  }

  async function ask(hostname, family) {
    const name = String(hostname);
    let answer;
    try {
      answer = JSON.parse(await __dns_lookup(name, family));
    } catch (error) {
      // A host error carries the resolver's code; it is re-thrown as an ordinary Error with that
      // code, which is the shape a caller of node:dns tests.
      const code = error && typeof error.code === "string" && error.code ? error.code : "EAI_FAIL";
      const detail =
        code === "EAI_FAIL" && error && error.message ? String(error.message) : undefined;
      throw failure(name, code, detail);
    }
    if (answer.length === 0) throw failure(name, "ENOTFOUND");
    return answer;
  }

  async function lookup(hostname, options) {
    const settings = settingsOf(options);
    const family = settings.family === 4 || settings.family === 6 ? settings.family : 0;
    const answer = await ask(hostname, family);
    if (settings.all === true) return answer;
    return { address: answer[0].address, family: answer[0].family };
  }

  async function resolve4(hostname) {
    const answer = await ask(hostname, 4);
    return answer.map(function (entry) {
      return entry.address;
    });
  }

  async function resolve6(hostname) {
    const answer = await ask(hostname, 6);
    return answer.map(function (entry) {
      return entry.address;
    });
  }

  async function resolve(hostname, rrtype) {
    const type = String(rrtype || "A").toUpperCase();
    if (type === "A") return resolve4(hostname);
    if (type === "AAAA") return resolve6(hostname);
    const error = new Error(
      "node:dns: " + type + " records are not supported by this runtime's resolver",
    );
    error.code = "ENOTSUP";
    throw error;
  }

  const dns = {
    lookup: lookup,
    resolve: resolve,
    resolve4: resolve4,
    resolve6: resolve6,
  };
  dns.default = dns;
  globalThis.__dns_module = dns;

  // node:dns is the same four calls with a callback instead of a promise. Node settles those on a
  // later turn, which is why the callback is queued rather than called where the promise lands.
  function nodeify(fn) {
    return function (...args) {
      const callback = typeof args[args.length - 1] === 'function' ? args.pop() : null;
      const promise = fn(...args);
      if (callback === null) return promise;
      promise.then(
        (value) => queueMicrotask(() => callback(null, value)),
        (error) => queueMicrotask(() => callback(error)),
      );
      return undefined;
    };
  }

  // lookup is the one call whose callback is not (err, value): Node spreads the single answer into
  // (err, address, family), and only { all: true } hands over the list as one argument.
  function lookupCallback(...args) {
    const callback = typeof args[args.length - 1] === 'function' ? args.pop() : null;
    const promise = lookup(...args);
    if (callback === null) return promise;
    const all = settingsOf(args[1]).all === true;
    promise.then(
      (value) =>
        queueMicrotask(() =>
          all ? callback(null, value) : callback(null, value.address, value.family),
        ),
      (error) => queueMicrotask(() => callback(error)),
    );
    return undefined;
  }

  const callbacks = {
    lookup: lookupCallback,
    resolve: nodeify(resolve),
    resolve4: nodeify(resolve4),
    resolve6: nodeify(resolve6),
  };
  callbacks.default = callbacks;
  globalThis.__dns_callback_module = callbacks;
})();
