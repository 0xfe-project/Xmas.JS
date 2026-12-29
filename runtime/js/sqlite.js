(function () {
  // xmas:sqlite, a synchronous SQLite interface. The engine is native (src/modules/sqlite.rs);
  // what is here is the shape scripts touch: Database, Statement, transactions, parameter binding.

  class SQLiteError extends Error {
    code;
    constructor(message, code) {
      super(message);
      this.name = 'SQLiteError';
      // Normalize SQLite error codes: rusqlite surfaces them as "SqliteFailure(Error { code: ..., extended_code: N }, Some("..."))"
      // but also as plain "SQLITE_BUSY: database is locked" style strings.
      if (code !== undefined) {
        this.code = code;
      } else {
        const m = /\b(SQLITE_[A-Z_]+)\b/.exec(message);
        this.code = m ? m[1] : undefined;
      }
    }
  }

  const call = (fn, ...args) => {
    try {
      return fn(...args);
    } catch (error) {
      if (error instanceof SQLiteError) throw error;
      throw new SQLiteError(String(error && error.message !== undefined ? error.message : error));
    }
  };

  const isBytes = (v) => v instanceof ArrayBuffer || ArrayBuffer.isView(v);

  function encode(value) {
    if (value === undefined || value === null) return null;
    switch (typeof value) {
      case 'boolean':
        return value ? 1 : 0;
      case 'bigint':
        return { $i: value.toString() };
      case 'number':
        return Number.isFinite(value) ? value : null;
      case 'string':
        return value;
    }
    if (isBytes(value)) {
      const view = value instanceof ArrayBuffer ? new Uint8Array(value) : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      return { $b: Buffer.from(view).toString('base64') };
    }
    throw new SQLiteError('Binding expected string, TypedArray, boolean, number, bigint or null');
  }

  function params(args) {
    if (args.length === 1 && args[0] !== null && typeof args[0] === 'object' && !isBytes(args[0])) {
      const source = args[0];
      if (Array.isArray(source)) return JSON.stringify(source.map(encode));
      const named = {};
      for (const key of Object.keys(source)) named[key] = encode(source[key]);
      return JSON.stringify(named);
    }
    return JSON.stringify(args.map(encode));
  }

  const constants = {
    SQLITE_OPEN_READONLY: 0x1,
    SQLITE_OPEN_READWRITE: 0x2,
    SQLITE_OPEN_CREATE: 0x4,
  };

  class Statement {
    #db;
    #sql;
    #class = null;
    #columns = [];
    #done = false;
    constructor(db, sql) {
      this.#db = db;
      this.#sql = sql;
      // Prepare once now, so a syntax error is thrown where the statement is made.
      this.#columns = db._run(sql, '[]', true).columns;
    }
    get native() {
      return this;
    }
    get columnNames() {
      return this.#columns.slice();
    }
    get paramsCount() {
      return (this.#sql.match(/\?|[:@$][A-Za-z_]\w*/g) || []).length;
    }
    toString() {
      return this.#sql;
    }
    as(Class) {
      this.#class = Class;
      return this;
    }
    #answer(args) {
      if (this.#done) throw new SQLiteError('Statement has finalized');
      return this.#db._run(this.#sql, params(args), false);
    }
    #shape(columns, row) {
      const out = {};
      columns.forEach((name, i) => {
        out[name] = row[i];
      });
      if (this.#class) Object.setPrototypeOf(out, this.#class.prototype);
      return out;
    }
    #cells(row) {
      return row.map((cell) => this.#db._cell(cell));
    }
    all(...args) {
      const answer = this.#answer(args);
      return answer.rows.map((row) => this.#shape(answer.columns, this.#cells(row)));
    }
    get(...args) {
      const answer = this.#answer(args);
      return answer.rows.length === 0 ? null : this.#shape(answer.columns, this.#cells(answer.rows[0]));
    }
    values(...args) {
      return this.#answer(args).rows.map((row) => this.#cells(row));
    }
    run(...args) {
      const answer = this.#answer(args);
      return { lastInsertRowid: this.#db._cell(answer.lastInsertRowid), changes: answer.changes };
    }
    *iterate(...args) {
      for (const row of this.all(...args)) yield row;
    }
    [Symbol.iterator]() {
      return this.iterate();
    }
    finalize() {
      this.#done = true;
    }
  }

  class Database {
    #id = 0;
    #safe;
    #cache = new Map();
    #depth = 0;
    constructor(filename = ':memory:', options = {}) {
      if (typeof options === 'number') {
        options = {
          readonly: (options & constants.SQLITE_OPEN_READONLY) !== 0,
          create: (options & constants.SQLITE_OPEN_CREATE) !== 0,
          readwrite: (options & constants.SQLITE_OPEN_READWRITE) !== 0,
        };
      }
      this.#safe = !!options.safeIntegers;
      // strict: SQLite doesn't have a strict-mode open flag; we accept and ignore this option
      // for compatibility with bun:sqlite which accepts it.
      const mode = options.readonly ? 'readonly' : options.create === false ? 'readwrite' : 'create';
      this.filename = String(filename);
      this.#id = call(__sqlite_open, this.filename, mode);
    }
    get inTransaction() {
      return this.#depth > 0;
    }
    get handle() {
      return this.#id;
    }
    _cell(cell) {
      if (cell !== null && typeof cell === 'object') {
        if ('$i' in cell) return this.#safe ? BigInt(cell.$i) : Number(cell.$i);
        if ('$b' in cell) return new Uint8Array(Buffer.from(cell.$b, 'base64'));
      }
      return cell;
    }
    _run(sql, args, probe) {
      if (!this.#id) throw new SQLiteError('Cannot use a closed database');
      // A probe only prepares: it reads the column names and runs nothing.
      if (probe) return { columns: JSON.parse(call(__sqlite_columns, this.#id, sql)) };
      return JSON.parse(call(__sqlite_run, this.#id, sql, args));
    }
    query(sql) {
      let statement = this.#cache.get(sql);
      if (!statement) {
        statement = new Statement(this, sql);
        this.#cache.set(sql, statement);
      }
      return statement;
    }
    prepare(sql, ...args) {
      const statement = new Statement(this, sql);
      return args.length ? Object.assign(statement, {}) : statement;
    }
    run(sql, ...args) {
      const answer = this._run(sql, params(args), false);
      return { lastInsertRowid: this._cell(answer.lastInsertRowid), changes: answer.changes };
    }
    exec(sql, ...args) {
      if (args.length === 0) {
        if (!this.#id) throw new SQLiteError('Cannot use a closed database');
        call(__sqlite_exec, this.#id, sql);
        return;
      }
      return this.run(sql, ...args);
    }
    transaction(fn) {
      const make = (begin) => (...args) => {
        const nested = this.#depth > 0;
        const name = 'xmas_sp_' + this.#depth;
        this.exec(nested ? 'SAVEPOINT ' + name : begin);
        this.#depth += 1;
        try {
          const result = fn.apply(this, args);
          this.#depth -= 1;
          this.exec(nested ? 'RELEASE ' + name : 'COMMIT');
          return result;
        } catch (error) {
          this.#depth -= 1;
          this.exec(nested ? 'ROLLBACK TO ' + name + '; RELEASE ' + name : 'ROLLBACK');
          throw error;
        }
      };
      const wrapped = make('BEGIN');
      wrapped.deferred = make('BEGIN DEFERRED');
      wrapped.immediate = make('BEGIN IMMEDIATE');
      wrapped.exclusive = make('BEGIN EXCLUSIVE');
      return wrapped;
    }
    close() {
      if (!this.#id) return;
      __sqlite_close(this.#id);
      this.#id = 0;
      this.#cache.clear();
    }
    [Symbol.dispose]() {
      this.close();
    }
  }

  globalThis.__sqlite_module = { Database, Statement, SQLiteError, constants, default: Database };

  // node:sqlite (Node 24 DatabaseSync / StatementSync), layered on the same native SQLite table.

  const makeNodeError = (code, message, Ctor = Error) => {
    const error = new Ctor(message);
    error.code = code;
    return error;
  };

  const callNode = (fn, ...args) => {
    try {
      return fn(...args);
    } catch (error) {
      const message = String(error && error.message !== undefined ? error.message : error);
      if (message.startsWith('ERR_INVALID_STATE: ')) {
        throw makeNodeError('ERR_INVALID_STATE', message.slice(19));
      }
      if (message.startsWith('ERR_INVALID_ARG_TYPE: ')) {
        throw makeNodeError('ERR_INVALID_ARG_TYPE', message.slice(22), TypeError);
      }
      throw makeNodeError('ERR_SQLITE_ERROR', message);
    }
  };

  const assertBoolean = (value, name) => {
    if (typeof value !== 'boolean') {
      throw makeNodeError(
        'ERR_INVALID_ARG_TYPE',
        `The "${name}" argument must be of type boolean.`,
        TypeError,
      );
    }
  };

  const normalizeLocation = (location) => {
    if (typeof location === 'string') return location;
    if (
      location instanceof URL ||
      (typeof location === 'object' &&
        location !== null &&
        typeof location.href === 'string' &&
        typeof location.protocol === 'string')
    ) {
      if (location.protocol !== 'file:') {
        throw makeNodeError('ERR_INVALID_URL_SCHEME', 'The URL must be of scheme file', TypeError);
      }
      return location.href;
    }
    if (ArrayBuffer.isView(location)) {
      return Buffer.from(location.buffer, location.byteOffset, location.byteLength).toString('utf8');
    }
    throw makeNodeError(
      'ERR_INVALID_ARG_TYPE',
      'The "location" argument must be of type string or an instance of Buffer or URL.',
      TypeError,
    );
  };

  const splitNodeParams = (args) => {
    let named = '';
    let start = 0;
    if (args.length > 0 && args[0] !== null && typeof args[0] === 'object' && !isBytes(args[0])) {
      const source = args[0];
      const bag = {};
      for (const key of Object.keys(source)) bag[key] = encode(source[key]);
      named = JSON.stringify(bag);
      start = 1;
    }
    const positional = JSON.stringify(args.slice(start).map(encode));
    return [named, positional];
  };

  const decodeNodeCell = (cell, readBigInts) => {
    if (cell !== null && typeof cell === 'object') {
      if ('$i' in cell) {
        if (readBigInts) return BigInt(cell.$i);
        throw makeNodeError(
          'ERR_OUT_OF_RANGE',
          'Value is too large to be represented as a JavaScript number: ' + cell.$i,
          RangeError,
        );
      }
      if ('$b' in cell) return new Uint8Array(Buffer.from(cell.$b, 'base64'));
    }
    return cell;
  };

  const nodeConstants = Object.freeze({
    SQLITE_CHANGESET_OMIT: 0,
    SQLITE_CHANGESET_REPLACE: 1,
    SQLITE_CHANGESET_ABORT: 2,
    SQLITE_CHANGESET_DATA: 1,
    SQLITE_CHANGESET_NOTFOUND: 2,
    SQLITE_CHANGESET_CONFLICT: 3,
    SQLITE_CHANGESET_CONSTRAINT: 4,
    SQLITE_CHANGESET_FOREIGN_KEY: 5,
    SQLITE_OK: 0,
    SQLITE_DENY: 1,
    SQLITE_IGNORE: 2,
    SQLITE_CREATE_INDEX: 1,
    SQLITE_CREATE_TABLE: 2,
    SQLITE_CREATE_TEMP_INDEX: 3,
    SQLITE_CREATE_TEMP_TABLE: 4,
    SQLITE_CREATE_TEMP_TRIGGER: 5,
    SQLITE_CREATE_TEMP_VIEW: 6,
    SQLITE_CREATE_TRIGGER: 7,
    SQLITE_CREATE_VIEW: 8,
    SQLITE_DELETE: 9,
    SQLITE_DROP_INDEX: 10,
    SQLITE_DROP_TABLE: 11,
    SQLITE_DROP_TEMP_INDEX: 12,
    SQLITE_DROP_TEMP_TABLE: 13,
    SQLITE_DROP_TEMP_TRIGGER: 14,
    SQLITE_DROP_TEMP_VIEW: 15,
    SQLITE_DROP_TRIGGER: 16,
    SQLITE_DROP_VIEW: 17,
    SQLITE_INSERT: 18,
    SQLITE_PRAGMA: 19,
    SQLITE_READ: 20,
    SQLITE_SELECT: 21,
    SQLITE_TRANSACTION: 22,
    SQLITE_UPDATE: 23,
    SQLITE_ATTACH: 24,
    SQLITE_DETACH: 25,
    SQLITE_ALTER_TABLE: 26,
    SQLITE_REINDEX: 27,
    SQLITE_ANALYZE: 28,
    SQLITE_CREATE_VTABLE: 29,
    SQLITE_DROP_VTABLE: 30,
    SQLITE_FUNCTION: 31,
    SQLITE_SAVEPOINT: 32,
    SQLITE_COPY: 0,
    SQLITE_RECURSIVE: 33,
  });

  const stmtToken = Symbol('node.sqlite.StatementSync');

  class StatementSync {
    #db;
    #handle;
    #sql;
    #readBigInts;
    #allowBareNamedParameters;
    #allowUnknownNamedParameters;
    #returnArrays;
    constructor(
      token,
      db,
      handle,
      sql,
      readBigInts,
      allowBareNamedParameters,
      allowUnknownNamedParameters,
      returnArrays,
    ) {
      if (token !== stmtToken) throw new Error('Illegal constructor');
      this.#db = db;
      this.#handle = handle;
      this.#sql = sql;
      this.#readBigInts = readBigInts;
      this.#allowBareNamedParameters = allowBareNamedParameters;
      this.#allowUnknownNamedParameters = allowUnknownNamedParameters;
      this.#returnArrays = returnArrays;
      // Validate SQL immediately at prepare() time.
      callNode(__sqlite_columns, handle, sql);
    }
    get sourceSQL() {
      return this.#sql;
    }
    setReadBigInts(enabled) {
      assertBoolean(enabled, 'enabled');
      this.#readBigInts = enabled;
    }
    setAllowBareNamedParameters(enabled) {
      assertBoolean(enabled, 'enabled');
      this.#allowBareNamedParameters = enabled;
    }
    setAllowUnknownNamedParameters(enabled) {
      assertBoolean(enabled, 'enabled');
      this.#allowUnknownNamedParameters = enabled;
    }
    setReturnArrays(enabled) {
      assertBoolean(enabled, 'enabled');
      this.#returnArrays = enabled;
    }
    #exec(args) {
      if (!this.#db.isOpen || this.#db._handle() !== this.#handle) {
        throw makeNodeError('ERR_INVALID_STATE', 'statement has been finalized');
      }
      const [named, positional] = splitNodeParams(args);
      const flags =
        (this.#readBigInts ? 1 : 0) |
        (this.#allowBareNamedParameters ? 2 : 0) |
        (this.#allowUnknownNamedParameters ? 4 : 0);
      return JSON.parse(callNode(__sqlite_run_node, this.#handle, this.#sql, named, positional, flags));
    }
    #shapeRow(columns, row) {
      const decoded = row.map((cell) => decodeNodeCell(cell, this.#readBigInts));
      if (this.#returnArrays) return decoded;
      const out = Object.create(null);
      for (let i = 0; i < columns.length; i++) out[columns[i]] = decoded[i];
      return out;
    }
    all(...args) {
      const answer = this.#exec(args);
      return answer.rows.map((row) => this.#shapeRow(answer.columns, row));
    }
    get(...args) {
      const answer = this.#exec(args);
      return answer.rows.length === 0 ? undefined : this.#shapeRow(answer.columns, answer.rows[0]);
    }
    run(...args) {
      const answer = this.#exec(args);
      return {
        changes: decodeNodeCell(answer.changes, this.#readBigInts),
        lastInsertRowid: decodeNodeCell(answer.lastInsertRowid, this.#readBigInts),
      };
    }
    iterate(...args) {
      const rows = this.all(...args);
      return (function* () {
        for (const row of rows) yield row;
      })();
    }
  }

  class DatabaseSync {
    #id = 0;
    #location;
    #readOnly;
    #readBigInts;
    #enableForeignKeyConstraints;
    #allowBareNamedParameters;
    #allowUnknownNamedParameters;
    #returnArrays;
    #timeout;
    constructor(location, options = {}) {
      this.#location = normalizeLocation(location);
      if (options !== undefined && (options === null || typeof options !== 'object')) {
        throw makeNodeError(
          'ERR_INVALID_ARG_TYPE',
          'The "options" argument must be of type object.',
          TypeError,
        );
      }
      const opts = options ?? {};
      const shouldOpen = opts.open !== undefined ? Boolean(opts.open) : true;
      this.#readOnly = Boolean(opts.readOnly);
      this.#readBigInts = Boolean(opts.readBigInts);
      this.#enableForeignKeyConstraints =
        opts.enableForeignKeyConstraints !== undefined
          ? Boolean(opts.enableForeignKeyConstraints)
          : true;
      this.#allowBareNamedParameters =
        opts.allowBareNamedParameters !== undefined
          ? Boolean(opts.allowBareNamedParameters)
          : true;
      this.#allowUnknownNamedParameters = Boolean(opts.allowUnknownNamedParameters);
      this.#returnArrays = Boolean(opts.returnArrays);
      if (opts.timeout !== undefined) {
        if (typeof opts.timeout !== 'number' || !Number.isFinite(opts.timeout)) {
          throw makeNodeError(
            'ERR_INVALID_ARG_TYPE',
            'The "options.timeout" property must be of type number.',
            TypeError,
          );
        }
        this.#timeout = Math.trunc(opts.timeout);
      }
      if (shouldOpen) this.open();
    }
    get isOpen() {
      return this.#id !== 0;
    }
    _handle() {
      return this.#id;
    }
    open() {
      if (this.#id !== 0) {
        throw makeNodeError('ERR_INVALID_STATE', 'database is already open');
      }
      const mode = this.#readOnly ? 'readonly' : 'create';
      const id = callNode(__sqlite_open, this.#location, mode);
      try {
        callNode(
          __sqlite_exec,
          id,
          this.#enableForeignKeyConstraints
            ? 'PRAGMA foreign_keys = ON;'
            : 'PRAGMA foreign_keys = OFF;',
        );
        if (this.#timeout !== undefined) {
          callNode(__sqlite_exec, id, 'PRAGMA busy_timeout = ' + this.#timeout + ';');
        }
      } catch (error) {
        __sqlite_close(id);
        throw error;
      }
      this.#id = id;
    }
    close() {
      if (!this.#id) {
        throw makeNodeError('ERR_INVALID_STATE', 'database is not open');
      }
      __sqlite_close(this.#id);
      this.#id = 0;
    }
    exec(sql) {
      if (!this.#id) {
        throw makeNodeError('ERR_INVALID_STATE', 'database is not open');
      }
      if (typeof sql !== 'string') {
        throw makeNodeError('ERR_INVALID_ARG_TYPE', 'The "sql" argument must be of type string.', TypeError);
      }
      callNode(__sqlite_exec, this.#id, sql);
    }
    prepare(sql) {
      if (!this.#id) {
        throw makeNodeError('ERR_INVALID_STATE', 'database is not open');
      }
      if (typeof sql !== 'string') {
        throw makeNodeError('ERR_INVALID_ARG_TYPE', 'The "sql" argument must be of type string.', TypeError);
      }
      return new StatementSync(
        stmtToken,
        this,
        this.#id,
        sql,
        this.#readBigInts,
        this.#allowBareNamedParameters,
        this.#allowUnknownNamedParameters,
        this.#returnArrays,
      );
    }
    location(dbName = 'main') {
      if (!this.#id) {
        throw makeNodeError('ERR_INVALID_STATE', 'database is not open');
      }
      if (typeof dbName !== 'string') {
        throw makeNodeError(
          'ERR_INVALID_ARG_TYPE',
          'The "dbName" argument must be of type string.',
          TypeError,
        );
      }
      const answer = JSON.parse(callNode(__sqlite_run, this.#id, 'PRAGMA database_list', '[]'));
      const row = answer.rows.find((entry) => entry[1] === dbName);
      return row && typeof row[2] === 'string' && row[2].length > 0 ? row[2] : null;
    }
    [Symbol.dispose]() {
      if (this.#id) this.close();
    }
  }

  globalThis.__node_sqlite_module = { DatabaseSync, StatementSync, constants: nodeConstants };
  if (
    globalThis.__module_module &&
    Array.isArray(globalThis.__module_module.builtinModules) &&
    !globalThis.__module_module.builtinModules.includes('node:sqlite')
  ) {
    globalThis.__module_module.builtinModules.push('node:sqlite');
  }
})();
