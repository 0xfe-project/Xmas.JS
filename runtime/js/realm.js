(function () {
  // xmas:realm, a source string evaluated as a module. The compiling is native
  // (src/modules/realm.rs); what is here is the shape a caller touches.
  //
  // Why a dynamic import rather than a host call: the engine evaluates a module itself, and that
  // evaluation waits for the module's own top-level await. A host function is synchronous, so it
  // could only ever answer "started". The promise an import answers with settles when the module
  // has finished, which is what an evaluation means.
  //
  // The specifier is passed on exactly as __realm_load named it. The loader checks its own table
  // before it tries the disk, so the name lands on the source that was just compiled; giving it a
  // './' prefix or escaping it would stop it matching the key.

  const realSetTimeout = globalThis.setTimeout;
  const realClearTimeout = globalThis.clearTimeout;

  function asModule(name) {
    return import(name);
  }

  // Plain fields, not #private: the same shape the other preludes keep, and it survives being
  // read by a tool that parses this file as a class body.
  const NAME = new WeakMap();
  const ID = new WeakMap();

  // A run that was waiting on a killed realm has a promise nobody will settle: the engine threw
  // out of the module's evaluation, so no import answer is coming. Keyed by realm id, so killing
  // one realm leaves the evaluations of every other realm alone.
  const WAITING = new Map();

  // A realm nobody holds any more gives back what the module table keeps for it: its compiled
  // sources, the values it provided (and the host callbacks inside them), its aliases. Not while
  // one of its evaluations is still in flight -- the engine may yet ask for a module it has not
  // loaded -- so such a realm is noted here and released when the last one settles.
  const DEFERRED_ERRORS = new Map();
  const REALM_DEFERRED = new Map();
  let nextDeferredErrorId = 1;
  Object.defineProperty(globalThis, '__realm_deferred_error', {
    value: function (errId) {
      return DEFERRED_ERRORS.get(errId);
    },
    configurable: true,
  });

  function releaseDeferredErrors(id) {
    const set = REALM_DEFERRED.get(id);
    if (!set) return;
    REALM_DEFERRED.delete(id);
    for (const errId of set) DEFERRED_ERRORS.delete(errId);
  }

  function releaseRealm(id) {
    releaseDeferredErrors(id);
    __realm_release(id);
  }

  const COLLECTED = new Set();
  const RELEASE =
    typeof FinalizationRegistry === 'function'
      ? new FinalizationRegistry(function (id) {
          if (WAITING.has(id)) COLLECTED.add(id);
          else releaseRealm(id);
        })
      : null;

  // Walks what a source imports, asks the linker about each specifier, and records every answer as
  // an alias before the engine links anything.
  //
  // The engine's own linker is synchronous and runs where no job queue exists, so an `async` linker
  // can never be called from it. The other order works: read the imports here, await the linker, and
  // leave the engine an alias to find, so its own resolution asks nothing.
  //
  // What the linker answers with is one of the three the realm hands out: source() for a module whose
  // text the caller has, values() for exports that are not a file, named() for a module already in
  // the table. `undefined` means "not mine": the loader resolves that specifier itself.
  async function linkGraph(id, identifier, source, linker) {
    // A module is its identifier, as it is in the engine: two specifiers answered with the same path
    // are one module, and a cycle is a walk coming back to a name it has already started rather than
    // a second copy of the same source.
    const byIdentifier = new Map();
    const walked = new Set();

    async function walk(name, where, text) {
      if (walked.has(name)) return;
      walked.add(name);
      for (const entry of specifiersOf(text)) {
        const specifier = entry.specifier;
        let answer;
        try {
          answer = await linker(specifier, where);
        } catch (error) {
          if (!entry.dynamic) throw error;
          const errId = nextDeferredErrorId++;
          DEFERRED_ERRORS.set(errId, error);
          let errSet = REALM_DEFERRED.get(id);
          if (!errSet) REALM_DEFERRED.set(id, (errSet = new Set()));
          errSet.add(errId);
          const target = __realm_compile(
            id,
            'deferred-error-' + errId + '.js',
            'throw globalThis.__realm_deferred_error(' + errId + ');',
          );
          __realm_alias(name, specifier, target);
          continue;
        }
        if (answer === undefined || answer === null) continue;
        if (typeof answer !== "object") {
          throw new TypeError(
            "linker: the answer for " + JSON.stringify(specifier) + " is not an object",
          );
        }
        const path =
          typeof answer.identifier === "string" && answer.identifier !== ""
            ? answer.identifier
            : specifier;
        let target;
        if (typeof answer.source === "string") {
          target = byIdentifier.get(path);
          if (target === undefined) {
            target = __realm_compile(id, path, answer.source);
            byIdentifier.set(path, target);
            await walk(target, path, answer.source);
          }
        } else if (answer.values !== undefined && answer.values !== null) {
          target = byIdentifier.get(path);
          if (target === undefined) {
            target = __realm_values(id, path, answer.values);
            byIdentifier.set(path, target);
          }
        } else if (typeof answer.module === "string" && answer.module !== "") {
          // The realm's own provide, if it has one under that name: nothing else's.
          target = __realm_named(id, answer.module);
        } else {
          throw new TypeError(
            "linker: the answer for " +
              JSON.stringify(specifier) +
              " is none of source(), values() or named()",
          );
        }
        __realm_alias(name, specifier, target);
      }
    }

    const root = __realm_compile(id, identifier, source);
    byIdentifier.set(identifier, root);
    await walk(root, identifier, source);
    return root;
  }
  // The specifiers a source imports, in the order they are written.
  //
  // The engine cannot be asked: it resolves a module's imports while linking, and linking is what has
  // not happened yet. So the source is read here, as text. The scan is a token stream rather than a
  // regular expression, so a specifier inside a comment or a string is not mistaken for an import; a
  // specifier computed at run time is invisible to it, and the loader resolves that one itself.
  const REGEX_AFTER_WORD = new Set([
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "case",
    "do",
    "else",
    "yield",
    "await",
  ]);

  function mayStartRegex(tokens) {
    const last = tokens[tokens.length - 1];
    if (last === undefined) return true;
    if (last.kind === "punct") {
      return last.value !== ")" && last.value !== "]" && last.value !== "}";
    }
    if (last.kind === "word") return REGEX_AFTER_WORD.has(last.value);
    return false;
  }

  function tokensOf(source) {
    const tokens = [];
    let at = 0;
    const length = source.length;
    const push = function (kind, value) {
      tokens.push({ kind: kind, value: value });
    };

    function skipSpace() {
      while (at < length) {
        const character = source[at];
        if (character === "/" && source[at + 1] === "/") {
          while (at < length && source[at] !== "\n") at++;
          continue;
        }
        if (character === "/" && source[at + 1] === "*") {
          at += 2;
          while (at < length && !(source[at] === "*" && source[at + 1] === "/")) at++;
          at += 2;
          continue;
        }
        if (
          character === " " ||
          character === "\t" ||
          character === "\n" ||
          character === "\r"
        ) {
          at++;
          continue;
        }
        break;
      }
    }

    function readString(quote) {
      at++;
      let value = "";
      while (at < length) {
        const character = source[at];
        if (character === "\\") {
          value += source[at + 1] === undefined ? "" : source[at + 1];
          at += 2;
          continue;
        }
        if (character === quote) {
          at++;
          break;
        }
        if (character === "\n") break;
        value += character;
        at++;
      }
      return value;
    }

    // A template is skipped whole: its interpolations can hold anything, and a specifier in one is
    // computed anyway.
    function skipTemplate() {
      at++;
      while (at < length) {
        const character = source[at];
        if (character === "\\") {
          at += 2;
          continue;
        }
        if (character === "`") {
          at++;
          return;
        }
        if (character === "$" && source[at + 1] === "{") {
          at += 2;
          let depth = 1;
          while (at < length && depth > 0) {
            if (source[at] === "{") depth++;
            else if (source[at] === "}") depth--;
            at++;
          }
          continue;
        }
        at++;
      }
    }

    function skipRegex() {
      at++;
      let inClass = false;
      while (at < length) {
        const character = source[at];
        if (character === "\\") {
          at += 2;
          continue;
        }
        if (character === "[") inClass = true;
        else if (character === "]") inClass = false;
        else if (character === "/" && !inClass) {
          at++;
          return;
        } else if (character === "\n") return;
        at++;
      }
    }

    while (at < length) {
      skipSpace();
      if (at >= length) break;
      const character = source[at];
      if (character === '"' || character === "'") {
        push("string", readString(character));
        continue;
      }
      if (character === "`") {
        skipTemplate();
        push("template", "");
        continue;
      }
      if (character === "/" && mayStartRegex(tokens)) {
        skipRegex();
        push("punct", "/");
        continue;
      }
      if (/[A-Za-z_$\u0080-\uffff]/.test(character)) {
        let value = "";
        while (at < length && /[A-Za-z0-9_$\u0080-\uffff]/.test(source[at])) {
          value += source[at];
          at++;
        }
        push("word", value);
        continue;
      }
      if (/[0-9]/.test(character)) {
        let value = "";
        while (at < length && /[0-9A-Za-z_.]/.test(source[at])) {
          value += source[at];
          at++;
        }
        push("number", value);
        continue;
      }
      push("punct", character);
      at++;
    }
    return tokens;
  }

  // The specifier written after the "from" of an import or export clause, if there is one.
  function fromSpecifier(tokens, start) {
    let depth = 0;
    const limit = Math.min(tokens.length, start + 400);
    for (let index = start; index < limit; index++) {
      const token = tokens[index];
      if (token.kind === "punct") {
        if (token.value === "{" || token.value === "(") {
          depth++;
        } else if (token.value === "}" || token.value === ")") {
          depth--;
          if (depth < 0) return undefined;
        } else if (token.value === ";" && depth === 0) {
          return undefined;
        }
        continue;
      }
      if (token.kind !== "word" || depth > 0) continue;
      if (token.value === "from") {
        const next = tokens[index + 1];
        return next !== undefined && next.kind === "string" ? next.value : undefined;
      }
      if (token.value === "import" || token.value === "export") return undefined;
    }
    return undefined;
  }

  function specifiersOf(source) {
    const tokens = tokensOf(source);
    const found = [];
    const seen = new Map();
    const add = function (specifier, dynamic) {
      const prev = seen.get(specifier);
      if (prev !== undefined) {
        if (!dynamic) prev.dynamic = false;
        return;
      }
      const entry = { specifier: specifier, dynamic: dynamic };
      seen.set(specifier, entry);
      found.push(entry);
    };
    for (let index = 0; index < tokens.length; index++) {
      const token = tokens[index];
      if (token.kind !== "word") continue;
      if (token.value !== "import" && token.value !== "export") continue;
      const before = tokens[index - 1];
      if (before !== undefined && before.kind === "punct" && before.value === ".") continue;
      const next = tokens[index + 1];
      if (next === undefined) continue;
      if (token.value === "import") {
        if (next.kind === "punct" && next.value === "(") {
          const specifier = tokens[index + 2];
          const close = tokens[index + 3];
          if (
            specifier !== undefined &&
            specifier.kind === "string" &&
            close !== undefined &&
            close.kind === "punct" &&
            close.value === ")"
          ) {
            add(specifier.value, true);
          }
          continue;
        }
        if (next.kind === "string") {
          add(next.value, false);
          continue;
        }
      }
      const specifier = fromSpecifier(tokens, index + 1);
      if (specifier !== undefined) add(specifier, false);
    }
    return found;
  }

  class Realm {
    constructor(options) {
      NAME.set(this, (options && options.name) || 'realm');
      const id = __realm_add();
      ID.set(this, id);
      if (RELEASE) RELEASE.register(this, id);
    }

    get name() {
      return NAME.get(this);
    }

    get killed() {
      return !__realm_alive(ID.get(this));
    }

    /**
     * `source` as the module `name`, linked and evaluated.
     *
     * Resolves once the module has finished, top-level await included, with its default export --
     * undefined for a module that has none, as eta's own realm answers.
     *
     * `options.linker` decides what an import means. It is called with `(specifier, identifier)`
     * for every specifier the source writes, before anything is linked, and answers with
     * {@link source}, {@link values} or {@link named}. It may be async: the walk awaits it.
     * `undefined` leaves a specifier to the loader's own resolution, which is what a linker that
     * only handles its own names wants.
     *
     * A specifier computed at run time (`import("m" + n)`) is not in the walk: the source is read as
     * text, and the loader resolves what is not there.
     */
    evaluate(source, options) {
      const id = ID.get(this);
      if (!__realm_alive(id)) {
        throw new Error('realm "' + NAME.get(this) + '" was killed');
      }
      if (typeof source !== 'string') {
        throw new TypeError('evaluate: source must be a string');
      }
      const settings = options || {};
      const name = settings.identifier || 'esm.js';
      const timeoutMs =
        typeof settings.timeoutMs === 'number' && Number.isFinite(settings.timeoutMs) && settings.timeoutMs > 0
          ? Math.floor(settings.timeoutMs)
          : 0;
      const turnTimeoutMs =
        typeof settings.turnTimeoutMs === 'number' &&
        Number.isFinite(settings.turnTimeoutMs) &&
        settings.turnTimeoutMs > 0
          ? Math.floor(settings.turnTimeoutMs)
          : 0;

      // From here until the evaluation settles the engine is running this realm's code, and the
      // interrupt answers by looking at that. It has to be said before the import, because the
      // import is where the loop runs.
      let timer = 0;
      const entry = {
        reject: null,
        id,
        token: 0,
        finished: false,
        clearTimer: function () {
          if (timer) {
            realClearTimeout(timer);
            timer = 0;
          }
        },
      };
      const waiting = new Promise(function (_, reject) {
        entry.reject = reject;
      });
      let pending = WAITING.get(id);
      if (!pending) WAITING.set(id, (pending = new Set()));
      pending.add(entry);

      if (timeoutMs > 0 && typeof realSetTimeout === 'function') {
        timer = realSetTimeout(function () {
          timer = 0;
          if (entry.finished) return;
          done();
          entry.reject(new Error('Script execution timed out after ' + timeoutMs + 'ms'));
        }, timeoutMs);
      }

      const done = function () {
        if (entry.finished) return;
        entry.finished = true;
        entry.clearTimer();
        pending.delete(entry);
        if (pending.size === 0 && WAITING.get(id) === pending) {
          WAITING.delete(id);
          if (COLLECTED.delete(id)) releaseRealm(id);
        }
        __realm_end(id, entry.token);
        entry.token = 0;
      };

      // With a linker the engine is not asked what an import means: the caller is, once for every
      // specifier the source writes, and each answer is recorded before this import starts. Without
      // one the source is registered as it stands and the engine resolves it the usual way.
      const start =
        typeof settings.linker === 'function'
          ? linkGraph(id, name, source, settings.linker)
          : __realm_load(id, name, source);
      const settled = Promise.resolve(start)
        .then(function (where) {
          if (entry.finished) return undefined;
          entry.token = __realm_begin(id, timeoutMs, turnTimeoutMs, String(where || ''));
          return asModule(where);
        })
        .then(function (namespace) {
          done();
          if (!namespace) return { value: undefined, identifier: name };
          return {
            value: Object.hasOwn(namespace, 'default') ? namespace.default : undefined,
            identifier: name,
          };
        }, function (error) {
          done();
          throw error;
        });
      // Whichever comes first: the module finishing, or the realm being killed/timed out under it.
      return Promise.race([settled, waiting]);
    }

    /**
     * `expression`, evaluated in this realm, answering with its value.
     *
     * This is the one call a host embedding reaches for when it has a string that is not a
     * module: a factory (`(fn) => (...args) => fn(...args)`), an object literal (`({})`), a
     * function the agent wrote down. The expression is wrapped as the default export of a
     * module and evaluated through {@link evaluate}, so it runs inside this realm with this
     * realm's prototypes -- which is the whole point: a host object handed to a script would
     * carry the host's prototype, and `x.constructor` would be a way back out.
     *
     * Only an expression, not a statement list: `export default` takes one expression, and a
     * caller with statements has `evaluate` to make them a module. The wrapper is why
     * `"function () {}"` has to be written `"(function () {})"` -- as a bare statement it
     * would be a declaration, not a value.
     *
     * Answers with the value itself, not an {@link Evaluation}: an expression has nowhere to
     * carry an identifier. `options.identifier` only names the evaluation for an error's stack,
     * and it repeats safely -- each call gets its own run number, so evaluating twice under one
     * name evaluates twice rather than answering with the first run.
     */
    eval(expression, options) {
      const id = ID.get(this);
      if (!__realm_alive(id)) {
        throw new Error('realm "' + NAME.get(this) + '" was killed');
      }
      if (typeof expression !== 'string') {
        throw new TypeError('eval: expression must be a string');
      }
      const name = (options && options.identifier) || 'eval.js';
      // The newlines keep a trailing line comment in the expression from swallowing the paren,
      // and a leading `(` keeps an object literal an expression rather than a block.
      //
      // The value, not the evaluation: a caller with an expression has nowhere to put an
      // identifier, and that is the whole difference from `evaluate`. A closing bracket left
      // out of the expression is a compile error the same way, so nothing is lost by it.
      return this.evaluate('export default (\n' + expression + '\n);', {
        identifier: name,
      }).then(function (evaluation) {
        return evaluation.value;
      });
    }

    /**
     * Whether `source` compiles as a module. Nothing is linked and nothing runs.
     *
     * A boolean rather than a compile that throws, because the caller this exists for has a snippet
     * it can read two ways and wants to try the second once the first is refused. Which readings
     * are tried is the caller's question; this only says whether one of them is a module.
     *
     * `options.identifier` names the source for the compiler -- its extension picks the language,
     * as it does everywhere else here.
     */
    parses(source, options) {
      const id = ID.get(this);
      if (!__realm_alive(id)) {
        throw new Error('realm "' + NAME.get(this) + '" was killed');
      }
      if (typeof source !== 'string') {
        throw new TypeError('parses: source must be a string');
      }
      const name = (options && options.identifier) || 'parse.js';
      return __realm_parses(id, name, source) === undefined;
    }

    /**
     * Makes `exports` the module `specifier`: an import of that name inside this realm sees each
     * value under its own name, and `default` as the default export.
     *
     * The name belongs to this realm alone: another realm providing the same name has its own
     * module under it, and an import inside either answers with its own. Nothing outside a realm
     * sees what it provided.
     *
     * An import in this same turn already sees it. Providing a name again replaces it for every
     * evaluation after that; a module that already imported the first one keeps it, as an import
     * binding does.
     */
    provide(specifier, exports) {
      const id = ID.get(this);
      if (!__realm_alive(id)) {
        throw new Error('realm "' + NAME.get(this) + '" was killed');
      }
      if (typeof specifier !== 'string' || specifier === '') {
        throw new TypeError('provide: a module needs a name');
      }
      if (exports === null || typeof exports !== 'object') {
        throw new TypeError('provide: exports must be an object');
      }
      __realm_provide(id, specifier, exports);
    }

    /**
     * The module `text`, as a linker's answer for a specifier.
     *
     * The walk compiles it, not this: it decides in which order the graph is compiled, and a module
     * reached twice is compiled once. `identifier` is the path the module claims, so its extension
     * picks the language and a relative import inside it resolves against its directory.
     */
    source(text, identifier) {
      if (typeof text !== 'string') {
        throw new TypeError('realm.source: text must be a string');
      }
      return { source: text, identifier: identifier };
    }

    /**
     * `exports`, as a linker's answer: a module that is not a file -- a host module, a provider, a
     * namespace the caller made up. Each key is a named export, `default` included.
     */
    values(exports, identifier) {
      if (exports === null || typeof exports !== 'object') {
        throw new TypeError('realm.values: exports must be an object');
      }
      return { values: exports, identifier: identifier };
    }

    /**
     * The module `name`, as a linker's answer: one already in the table, either provided or
     * compiled earlier by this same walk.
     */
    named(name) {
      if (typeof name !== 'string' || name === '') {
        throw new TypeError('realm.named: a module needs a name');
      }
      return { module: name };
    }

    /**
     * Stops the realm: code running now is interrupted on its next statement, later calls throw,
     * an evaluation waiting on it is rejected rather than left hanging, and what the module table
     * held for it is let go.
     */
    kill() {
      const id = ID.get(this);
      __realm_kill(id);
      const reason = new Error('realm "' + NAME.get(this) + '" was killed');
      const pending = WAITING.get(id);
      if (pending) {
        WAITING.delete(id);
        for (const entry of pending) {
          entry.finished = true;
          entry.clearTimer();
          entry.reject(reason);
        }
      }
      COLLECTED.delete(id);
      releaseRealm(id);
    }
  }

  function createRealm(options) {
    return new Realm(options);
  }

  /**
   * Rejects every evaluation of a killed realm still waiting, saying why. Called by the driver when
   * an interrupt stopped a run: the module's evaluation was thrown out of, so no import answer is
   * coming and whoever awaited it would wait forever without this. A live realm's evaluations are
   * not this one's to end: they go on.
   */
  function abandon(reason) {
    let any = false;
    for (const [id, pending] of WAITING) {
      if (__realm_alive(id)) continue;
      WAITING.delete(id);
      for (const entry of pending) {
        entry.finished = true;
        entry.clearTimer();
        entry.reject(reason instanceof Error ? reason : new Error(String(reason)));
        any = true;
      }
      COLLECTED.delete(id);
      releaseRealm(id);
    }
    __realm_end(-1, 0);
    return any;
  }

  function abandonTimeout(id, token, ms) {
    const pending = WAITING.get(id);
    if (!pending) return false;
    let found = null;
    for (const entry of pending) {
      if (entry.token === token) {
        found = entry;
        break;
      }
    }
    if (!found) return false;
    found.finished = true;
    found.token = 0;
    found.clearTimer();
    pending.delete(found);
    if (pending.size === 0 && WAITING.get(id) === pending) {
      WAITING.delete(id);
      if (COLLECTED.delete(id)) releaseRealm(id);
    }
    found.reject(new Error('Script execution timed out after ' + ms + 'ms'));
    return true;
  }

  globalThis.__realm_module = { abandon: abandon, abandonTimeout: abandonTimeout, createRealm: createRealm, Realm: Realm, default: createRealm };
})();
