
// Intl.DateTimeFormat, Intl.NumberFormat, Intl.PluralRules and Intl.Segmenter, and the Date,
// Number and BigInt methods that delegate to them.
//
// The heavy part -- the zone rules, the calendar, the CLDR patterns and the decimal rounding -- is
// in Rust behind __intl_format and __intl_number. What is here is the part the specification puts in JS: reading the options,
// negotiating the locale list, resolving the defaults, and splitting the result into parts.

(function () {
  'use strict';

  const zoneNamesJson = __intl_zone_names();
  const allZones = JSON.parse(zoneNamesJson);

  // --- locale negotiation ---------------------------------------------------

  function wellFormed(tag) {
    return typeof tag === 'string' && /^[A-Za-z]{2,8}(-[A-Za-z0-9]{1,8})*$/.test(tag);
  }

  function canonicalTag(tag) {
    const [language, ...rest] = tag.toLowerCase().split('-');
    const parts = [language];
    for (const part of rest) {
      if (part.length === 4 && /^[a-z]+$/.test(part)) {
        parts.push(part[0].toUpperCase() + part.slice(1));
      } else if (part.length === 2) {
        parts.push(part.toUpperCase());
      } else {
        parts.push(part);
      }
    }
    return parts.join('-');
  }

  // A locale list is anything from a string to an array of strings; each entry may carry
  // -u- extensions, which are dropped here because nothing in this implementation reads them.
  function localeList(locales) {
    let list;
    if (locales === undefined || locales === null) return [];
    if (typeof locales === 'string') list = [locales];
    else if (Array.isArray(locales)) list = locales.slice();
    else list = [String(locales)];
    return list.map((entry) => {
      const tag = String(entry);
      if (!wellFormed(tag)) {
        const error = new RangeError('Incorrect locale information provided');
        error.name = 'RangeError';
        throw error;
      }
      return canonicalTag(tag.split('-u-')[0]);
    });
  }

  // The default locale of this runtime: the process environment when it names one, en-US
  // otherwise. There is no per-host locale lookup without a system API.
  function defaultLocale(category) {
    try {
      const value = process.env.LC_ALL || process.env[category || 'LC_TIME'] || process.env.LANG;
      if (value) {
        const tag = value.split('.')[0].replace('_', '-');
        if (wellFormed(tag)) return canonicalTag(tag);
      }
    } catch {}
    return 'en-US';
  }

  function supportedLocalesOf(list) {
    return list.slice();
  }

  // --- option reading -------------------------------------------------------

  const WEEKDAYS = ['narrow', 'short', 'long'];
  const MONTHS = ['numeric', '2-digit', 'narrow', 'short', 'long'];
  const NUMERIC = ['numeric', '2-digit'];
  const STYLES = ['full', 'long', 'medium', 'short'];
  const ZONE_STYLES = ['short', 'long', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric'];

  function readString(options, name, allowed) {
    const value = options[name];
    if (value === undefined) return undefined;
    const text = String(value);
    if (!allowed.includes(text)) {
      const error = new RangeError('Value ' + text + ' out of range for option ' + name);
      error.name = 'RangeError';
      throw error;
    }
    return text;
  }

  function readBool(options, name) {
    const value = options[name];
    return value === undefined ? undefined : Boolean(value);
  }

  function readOptions(options) {
    if (options === undefined || options === null) options = {};
    if (typeof options !== 'object' && typeof options !== 'function') {
      const error = new TypeError('Options must be an object');
      error.name = 'TypeError';
      throw error;
    }
    const dateStyle = readString(options, 'dateStyle', STYLES);
    const timeStyle = readString(options, 'timeStyle', STYLES);
    if (dateStyle !== undefined || timeStyle !== undefined) {
      for (const name of ['weekday', 'era', 'year', 'month', 'day', 'hour', 'minute', 'second', 'fractionalSecondDigits', 'dayPeriod', 'timeZoneName']) {
        if (options[name] !== undefined) {
          const error = new TypeError('Option ' + name + ' can not be set together with dateStyle or timeStyle');
          error.name = 'TypeError';
          throw error;
        }
      }
    }
    return {
      dateStyle,
      timeStyle,
      weekday: readString(options, 'weekday', WEEKDAYS),
      year: readString(options, 'year', NUMERIC),
      month: readString(options, 'month', MONTHS),
      day: readString(options, 'day', NUMERIC),
      hour: readString(options, 'hour', NUMERIC),
      minute: readString(options, 'minute', NUMERIC),
      second: readString(options, 'second', NUMERIC),
      hour12: readBool(options, 'hour12'),
      hourCycle: readString(options, 'hourCycle', ['h11', 'h12', 'h23', 'h24']),
      timeZone: options.timeZone === undefined ? undefined : String(options.timeZone),
      timeZoneName: readString(options, 'timeZoneName', ZONE_STYLES),
      calendar: options.calendar === undefined ? undefined : String(options.calendar),
      numberingSystem: options.numberingSystem === undefined ? undefined : String(options.numberingSystem),
    };
  }

  // ToDateTimeOptions: the default fields a formatter gets when it names none. A DateTimeFormat
  // (required "any", defaults "date") with no date and no time field shows the date; Date's
  // toLocaleString shows both, toLocaleDateString the date, toLocaleTimeString the time. A field
  // on the other side does not count: toLocaleDateString with only an hour still gets the date.
  function withDefaults(requested, required, defaults) {
    const dateNamed = ['weekday', 'year', 'month', 'day'].some((name) => requested[name] !== undefined);
    const timeNamed = ['hour', 'minute', 'second'].some((name) => requested[name] !== undefined);
    let needDefaults = true;
    if ((required === 'date' || required === 'any') && dateNamed) needDefaults = false;
    if ((required === 'time' || required === 'any') && timeNamed) needDefaults = false;
    if (requested.dateStyle !== undefined || requested.timeStyle !== undefined) needDefaults = false;
    if (required === 'date' && requested.timeStyle !== undefined) throw typeError('Invalid option : timeStyle');
    if (required === 'time' && requested.dateStyle !== undefined) throw typeError('Invalid option : dateStyle');
    const out = Object.assign({}, requested);
    if (needDefaults && (defaults === 'date' || defaults === 'all')) {
      out.year = out.month = out.day = 'numeric';
    }
    if (needDefaults && (defaults === 'time' || defaults === 'all')) {
      out.hour = out.minute = out.second = 'numeric';
    }
    return out;
  }

  // The fields a resolved formatter carries, in the shape __intl_format reads. The hour cycle is
  // resolved in Rust, against the locale's own.
  function fieldOptions(requested, locale, timeZone) {
    return {
      locale,
      timeZone,
      month: requested.month,
      day: requested.day,
      year: requested.year,
      hour: requested.hour,
      minute: requested.minute,
      second: requested.second,
      hour12: requested.hour12,
      hourCycle: requested.hourCycle,
      weekday: requested.weekday,
      timeZoneName: requested.timeZoneName,
      dateStyle: requested.dateStyle,
      timeStyle: requested.timeStyle,
    };
  }

  // Everything a formatter needs from its arguments, the way Date's methods and the constructor
  // share it.
  function setUp(locales, options, required, defaults) {
    const list = localeList(locales);
    const requested = withDefaults(readOptions(options), required, defaults);
    const locale = list.length ? list[0] : defaultLocale();
    const timeZone = requested.timeZone === undefined ? systemZone() : canonicalZone(requested.timeZone);
    return { requested, locale, timeZone, fields: fieldOptions(requested, locale, timeZone) };
  }

  class DateTimeFormat {
    #options;
    #resolved;

    constructor(locales, options) {
      const { requested, locale, timeZone, fields } = setUp(locales, options, 'any', 'date');
      this.#options = fields;
      this.#resolved = resolveOptions(requested, locale, timeZone, fields);
    }

    get format() {
      const self = this;
      return function format(date) {
        const time = toEpoch(date);
        if (time === null) return 'Invalid Date';
        return JSON.parse(__intl_format(self.#options.timeZone, time, self.#options)).text;
      };
    }

    formatToParts(date) {
      const time = toEpoch(date);
      if (time === null) {
        const error = new RangeError('Invalid time value');
        error.name = 'RangeError';
        throw error;
      }
      return JSON.parse(__intl_format(this.#options.timeZone, time, this.#options)).parts;
    }

    formatRange(from, to) {
      const a = toEpoch(from);
      const b = toEpoch(to);
      if (a === null || b === null) {
        const error = new RangeError('Invalid time value');
        error.name = 'RangeError';
        throw error;
      }
      if (a > b) {
        const error = new RangeError('Start date is after end date');
        error.name = 'RangeError';
        throw error;
      }
      const left = JSON.parse(__intl_format(this.#options.timeZone, a, this.#options)).text;
      const right = JSON.parse(__intl_format(this.#options.timeZone, b, this.#options)).text;
      return left + ' – ' + right;
    }

    formatRangeToParts(from, to) {
      const a = toEpoch(from);
      const b = toEpoch(to);
      if (a === null || b === null) {
        const error = new RangeError('Invalid time value');
        error.name = 'RangeError';
        throw error;
      }
      if (a > b) {
        const error = new RangeError('Start date is after end date');
        error.name = 'RangeError';
        throw error;
      }
      const parts = this.formatToParts(a);
      parts.push({ type: 'literal', value: ' – ', source: 'shared' });
      for (const part of this.formatToParts(b)) parts.push({ ...part, source: 'endRange' });
      return parts;
    }

    resolvedOptions() {
      return Object.assign({}, this.#resolved);
    }

    get [Symbol.toStringTag]() {
      return 'Intl.DateTimeFormat';
    }
  }

  // --- zones ----------------------------------------------------------------

  // The compiled tzdb is the list of zones that resolve; anything else is a RangeError, which is
  // what the specification asks for and what a caller depending on typo detection expects.
  function canonicalZone(id) {
    const text = String(id);
    if (text === 'UTC' || text.toLowerCase() === 'utc' || allZones.includes(text)) return text;
    const error = new RangeError('Invalid time zone specified: ' + text);
    error.name = 'RangeError';
    throw error;
  }

  function systemZone() {
    const value = process.env.TZ;
    if (value) {
      try {
        return canonicalZone(value);
      } catch {}
    }
    return 'UTC';
  }

  // --- times ----------------------------------------------------------------

  // A Date, a number, or anything with a valueOf: the epoch milliseconds, or null for an invalid
  // Date, which formats as "Invalid Date" rather than throwing.
  function toEpoch(value) {
    if (value === undefined) return Date.now();
    if (typeof value === 'number') return Number.isFinite(value) ? value : null;
    if (value instanceof Date) {
      const time = value.getTime();
      return Number.isNaN(time) ? null : time;
    }
    // A string is not coerced: Number("2024") would silently mean 2024 milliseconds. The
    // specification takes a number or a Date, and a host handing over a value it built itself
    // expects a string to be rejected rather than turned into a date in 1970.
    if (typeof value !== 'object') return null;
    const number = Number(value);
    return Number.isFinite(number) ? number : null;
  }

  // What resolvedOptions reports, in the order V8 reports it: the hour cycle when the pattern has
  // an hour, then each field the pattern has, at the width it has it (a minute asked for as
  // "numeric" next to an hour is "2-digit"; Rust reads them off the pattern the way V8 does), then
  // the styles.
  function resolveOptions(requested, locale, timeZone, fields) {
    const resolved = {
      locale,
      calendar: 'gregory',
      numberingSystem: 'latn',
      timeZone,
    };
    const answer = JSON.parse(__intl_resolve(fields));
    if (answer.hourCycle !== undefined) {
      resolved.hourCycle = answer.hourCycle;
      resolved.hour12 = answer.hourCycle === 'h11' || answer.hourCycle === 'h12';
    }
    Object.assign(resolved, answer.fields);
    if (requested.dateStyle !== undefined) resolved.dateStyle = requested.dateStyle;
    if (requested.timeStyle !== undefined) resolved.timeStyle = requested.timeStyle;
    return resolved;
  }

  // --- the Date prototype ---------------------------------------------------

  function patchDate() {
    const proto = Date.prototype;
    if (!proto || proto.toLocaleString.xmas) return;
    const methods = {
      toLocaleString: ['any', 'all'],
      toLocaleDateString: ['date', 'date'],
      toLocaleTimeString: ['time', 'time'],
    };
    for (const [name, [required, defaults]] of Object.entries(methods)) {
      const original = proto[name];
      const replacement = function (locales, options) {
        if (this instanceof Date && Number.isNaN(this.getTime())) return 'Invalid Date';
        // Built directly rather than through a DateTimeFormat instance: the patch has to work
        // for a Date, and a Date coerced to a string would carry the local zone.
        const { timeZone, fields } = setUp(locales, options, required, defaults);
        const time = this.getTime();
        if (Number.isNaN(time)) return 'Invalid Date';
        return JSON.parse(__intl_format(timeZone, time, fields)).text;
      };
      replacement.xmas = true;
      Object.defineProperty(replacement, 'name', { value: name });
      Object.defineProperty(replacement, 'length', { value: 0 });
      proto[name] = replacement;
      void original;
    }
  }

  // --- Intl.NumberFormat ----------------------------------------------------
  //
  // The options are read here, in the order ECMA-402 reads them, and resolved into the shape
  // __intl_number takes; the rounding and the rendering are in Rust (modules/intl/number.rs),
  // on the number's decimal digits.

  function rangeError(message) {
    const error = new RangeError(message);
    error.name = 'RangeError';
    return error;
  }

  function typeError(message) {
    const error = new TypeError(message);
    error.name = 'TypeError';
    return error;
  }

  // GetOption: undefined is the fallback, anything else is coerced and checked against the list.
  function getOption(options, name, type, values, fallback) {
    let value = options[name];
    if (value === undefined) return fallback;
    value = type === 'boolean' ? Boolean(value) : String(value);
    if (values !== undefined && !values.includes(value)) {
      throw rangeError(name + ' value ' + value + ' is out of range.');
    }
    return value;
  }

  function defaultNumberOption(value, minimum, maximum, fallback, name) {
    if (value === undefined) return fallback;
    const number = Number(value);
    if (Number.isNaN(number) || number < minimum || number > maximum) {
      throw rangeError(name + ' value is out of range.');
    }
    return Math.floor(number);
  }

  function getNumberOption(options, name, minimum, maximum, fallback) {
    return defaultNumberOption(options[name], minimum, maximum, fallback, name);
  }

  const ROUNDING_INCREMENTS = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];
  const ROUNDING_MODES = ['ceil', 'floor', 'expand', 'trunc', 'halfCeil', 'halfFloor', 'halfExpand', 'halfTrunc', 'halfEven'];

  // SetNumberFormatDigitOptions. Compact notation with no digit options rounds its own way: two
  // significant digits or a whole number, whichever keeps more (1.2K, 12K, 123K).
  function digitOptions(options, resolved, mnfdDefault, mxfdDefault, notation) {
    const mnid = getNumberOption(options, 'minimumIntegerDigits', 1, 21, 1);
    let mnfd = options.minimumFractionDigits;
    let mxfd = options.maximumFractionDigits;
    let mnsd = options.minimumSignificantDigits;
    let mxsd = options.maximumSignificantDigits;
    resolved.minimumIntegerDigits = mnid;
    const roundingIncrement = getNumberOption(options, 'roundingIncrement', 1, 5000, 1);
    if (!ROUNDING_INCREMENTS.includes(roundingIncrement)) throw rangeError('roundingIncrement value is out of range.');
    const roundingMode = getOption(options, 'roundingMode', 'string', ROUNDING_MODES, 'halfExpand');
    const roundingPriority = getOption(options, 'roundingPriority', 'string', ['auto', 'morePrecision', 'lessPrecision'], 'auto');
    const trailingZeroDisplay = getOption(options, 'trailingZeroDisplay', 'string', ['auto', 'stripIfInteger'], 'auto');
    if (roundingIncrement !== 1) mxfdDefault = mnfdDefault;
    const hasSd = mnsd !== undefined || mxsd !== undefined;
    const hasFd = mnfd !== undefined || mxfd !== undefined;
    let needSd = true;
    let needFd = true;
    if (roundingPriority === 'auto') {
      needSd = hasSd;
      if (needSd || (!hasFd && notation === 'compact')) needFd = false;
    }
    if (!needSd && !needFd) {
      resolved.minimumFractionDigits = 0;
      resolved.maximumFractionDigits = 0;
      resolved.minimumSignificantDigits = 1;
      resolved.maximumSignificantDigits = 2;
      return { roundingType: 'morePrecision', roundingIncrement, roundingMode, roundingPriority: 'morePrecision', trailingZeroDisplay };
    }
    // Read in the specification's order; reported below with the fraction digits first.
    let significant;
    if (needSd) {
      if (hasSd) {
        mnsd = defaultNumberOption(mnsd, 1, 21, 1, 'minimumSignificantDigits');
        mxsd = defaultNumberOption(mxsd, mnsd, 21, 21, 'maximumSignificantDigits');
      } else {
        mnsd = 1;
        mxsd = 21;
      }
      significant = [mnsd, mxsd];
    }
    if (needFd) {
      if (hasFd) {
        mnfd = defaultNumberOption(mnfd, 0, 100, undefined, 'minimumFractionDigits');
        mxfd = defaultNumberOption(mxfd, 0, 100, undefined, 'maximumFractionDigits');
        if (mnfd === undefined) mnfd = Math.min(mnfdDefault, mxfd);
        else if (mxfd === undefined) mxfd = Math.max(mxfdDefault, mnfd);
        else if (mnfd > mxfd) throw rangeError('maximumFractionDigits value is out of range.');
      } else {
        mnfd = mnfdDefault;
        mxfd = mxfdDefault;
      }
      resolved.minimumFractionDigits = mnfd;
      resolved.maximumFractionDigits = mxfd;
    }
    if (significant !== undefined) {
      resolved.minimumSignificantDigits = significant[0];
      resolved.maximumSignificantDigits = significant[1];
    }
    let roundingType;
    if (roundingPriority === 'auto') roundingType = needSd ? 'significantDigits' : 'fractionDigits';
    else roundingType = roundingPriority;
    if (roundingIncrement !== 1) {
      if (roundingType !== 'fractionDigits') throw typeError('roundingIncrement can only be used with fraction digits');
      if (mxfd !== mnfd) throw rangeError('maximumFractionDigits value is out of range.');
    }
    return { roundingType, roundingIncrement, roundingMode, roundingPriority, trailingZeroDisplay };
  }

  // The resolved options, in the order resolvedOptions() reports them, and the extra fields the
  // renderer reads.
  function initializeNumberFormat(locales, options) {
    const list = localeList(locales);
    if (options === undefined) options = {};
    else if (options === null) throw typeError('Cannot convert undefined or null to object');
    else options = Object(options);
    getOption(options, 'localeMatcher', 'string', ['lookup', 'best fit'], 'best fit');
    const numberingSystem = getOption(options, 'numberingSystem', 'string', undefined, undefined);
    if (numberingSystem !== undefined && !/^[A-Za-z0-9]{3,8}(-[A-Za-z0-9]{3,8})*$/.test(numberingSystem)) {
      throw rangeError('Invalid numberingSystem : ' + numberingSystem);
    }
    const locale = list.length ? list[0] : defaultLocale('LC_NUMERIC');

    // SetNumberFormatUnitOptions.
    const style = getOption(options, 'style', 'string', ['decimal', 'percent', 'currency', 'unit'], 'decimal');
    let currency = getOption(options, 'currency', 'string', undefined, undefined);
    if (currency !== undefined && !/^[A-Za-z]{3}$/.test(currency)) throw rangeError('Invalid currency code : ' + currency);
    const currencyDisplay = getOption(options, 'currencyDisplay', 'string', ['code', 'symbol', 'narrowSymbol', 'name'], 'symbol');
    const currencySign = getOption(options, 'currencySign', 'string', ['standard', 'accounting'], 'standard');
    const unit = getOption(options, 'unit', 'string', undefined, undefined);
    getOption(options, 'unitDisplay', 'string', ['short', 'narrow', 'long'], 'short');
    if (style === 'currency' && currency === undefined) throw typeError('Currency code is required with currency style.');
    if (style === 'unit') {
      if (unit === undefined) throw typeError('Unit is required with unit style.');
      throw rangeError('Intl.NumberFormat: style "unit" is not supported by this runtime');
    }

    const resolved = { locale, numberingSystem: 'latn', style };
    let mnfdDefault = 0;
    let mxfdDefault = style === 'percent' ? 0 : 3;
    if (style === 'currency') {
      currency = currency.toUpperCase();
      resolved.currency = currency;
      resolved.currencyDisplay = currencyDisplay;
      resolved.currencySign = currencySign;
    }

    const notation = getOption(options, 'notation', 'string', ['standard', 'scientific', 'engineering', 'compact'], 'standard');
    // The currency's own minor unit is the default only in standard notation.
    if (style === 'currency' && notation === 'standard') mnfdDefault = mxfdDefault = __intl_currency_digits(currency);
    const digits = digitOptions(options, resolved, mnfdDefault, mxfdDefault, notation);
    const compactDisplay = getOption(options, 'compactDisplay', 'string', ['short', 'long'], 'short');
    const defaultUseGrouping = notation === 'compact' ? 'min2' : 'auto';

    // GetBooleanOrStringNumberFormatOption for useGrouping.
    let useGrouping = options.useGrouping;
    if (useGrouping === undefined) useGrouping = defaultUseGrouping;
    else if (useGrouping === true) useGrouping = 'always';
    else if (!useGrouping) useGrouping = false;
    else {
      useGrouping = String(useGrouping);
      if (useGrouping === 'true' || useGrouping === 'false') useGrouping = defaultUseGrouping;
      else if (!['min2', 'auto', 'always'].includes(useGrouping)) throw rangeError('useGrouping value ' + useGrouping + ' is out of range.');
    }
    const signDisplay = getOption(options, 'signDisplay', 'string', ['auto', 'never', 'always', 'exceptZero', 'negative'], 'auto');

    resolved.useGrouping = useGrouping;
    resolved.notation = notation;
    if (notation === 'compact') resolved.compactDisplay = compactDisplay;
    resolved.signDisplay = signDisplay;
    resolved.roundingIncrement = digits.roundingIncrement;
    resolved.roundingMode = digits.roundingMode;
    resolved.roundingPriority = digits.roundingPriority;
    resolved.trailingZeroDisplay = digits.trailingZeroDisplay;

    const render = JSON.stringify(Object.assign({}, resolved, { roundingType: digits.roundingType }));
    return { resolved, render };
  }

  // ToPrimitive with the number hint, which the language does not expose by itself.
  function toPrimitiveNumber(value) {
    const exotic = value[Symbol.toPrimitive];
    if (exotic !== undefined && exotic !== null) {
      const result = exotic.call(value, 'number');
      if (result === null || (typeof result !== 'object' && typeof result !== 'function')) return result;
      throw typeError('Cannot convert object to primitive value');
    }
    for (const name of ['valueOf', 'toString']) {
      const method = value[name];
      if (typeof method === 'function') {
        const result = method.call(value);
        if (result === null || (typeof result !== 'object' && typeof result !== 'function')) return result;
      }
    }
    throw typeError('Cannot convert object to primitive value');
  }

  // ToIntlMathematicalValue: a Number as it is, a BigInt as its digits, a string as its numeric
  // literal as written -- never through a float.
  function mathematicalValue(value) {
    if (value !== null && (typeof value === 'object' || typeof value === 'function')) value = toPrimitiveNumber(value);
    if (typeof value === 'bigint') return String(value);
    if (typeof value === 'string') {
      const text = value.trim();
      if (text === '') return '0';
      if (/^[+-]?Infinity$/.test(text)) return text;
      if (/^0[xX][0-9a-fA-F]+$|^0[oO][0-7]+$|^0[bB][01]+$/.test(text)) return String(BigInt(text));
      if (/^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$/.test(text)) {
        // Exact, as long as it is within the range of a double; past it V8 says infinity.
        return Number.isFinite(Number(text)) ? text : Number(text);
      }
      return 'NaN';
    }
    // A Number goes over as it is: the Rust side writes its shortest round-trip digits.
    return Number(value);
  }

  const numberFormatSlots = new WeakMap();

  function numberFormatSlot(object, method) {
    const slot = typeof object === 'object' && object !== null ? numberFormatSlots.get(object) : undefined;
    if (slot === undefined) {
      throw typeError('Method Intl.NumberFormat.prototype.' + method + ' called on incompatible receiver');
    }
    return slot;
  }

  function formatNumberToParts(slot, value) {
    return JSON.parse(__intl_number(mathematicalValue(value), slot.render));
  }

  function formatNumber(slot, value) {
    let text = '';
    for (const part of formatNumberToParts(slot, value)) text += part.value;
    return text;
  }

  // A function rather than a class: the specification lets NumberFormat be called without new.
  function NumberFormat(locales, options) {
    if (new.target === undefined) return new NumberFormat(locales, options);
    numberFormatSlots.set(this, Object.assign(initializeNumberFormat(locales, options), { bound: undefined }));
  }
  Object.defineProperty(NumberFormat, 'length', { value: 0 });
  Object.defineProperties(NumberFormat.prototype, {
    format: {
      configurable: true,
      enumerable: false,
      get() {
        const slot = numberFormatSlot(this, 'format');
        if (slot.bound === undefined) {
          const bound = (value) => formatNumber(slot, value);
          Object.defineProperty(bound, 'name', { value: '' });
          slot.bound = bound;
        }
        return slot.bound;
      },
    },
    formatToParts: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function formatToParts(value) {
        return formatNumberToParts(numberFormatSlot(this, 'formatToParts'), value);
      },
    },
    resolvedOptions: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function resolvedOptions() {
        return Object.assign({}, numberFormatSlot(this, 'resolvedOptions').resolved);
      },
    },
    [Symbol.toStringTag]: { configurable: true, value: 'Intl.NumberFormat' },
  });
  Object.defineProperty(NumberFormat, 'supportedLocalesOf', {
    configurable: true,
    writable: true,
    enumerable: false,
    value: function supportedLocalesOf(locales) {
      return localeList(locales).slice();
    },
  });

  // Number.prototype.toLocaleString and BigInt.prototype.toLocaleString delegate to it. The
  // formatter for no locale and no options is the common case and is built once.
  let defaultNumberFormat;

  function formatWith(locales, options, value) {
    if (locales === undefined && options === undefined) {
      if (defaultNumberFormat === undefined) defaultNumberFormat = new NumberFormat();
      return defaultNumberFormat.format(value);
    }
    return new NumberFormat(locales, options).format(value);
  }

  function patchNumbers() {
    // valueOf is thisNumberValue / thisBigIntValue: a TypeError for anything else.
    const patch = (proto, valueOf) => {
      const toLocaleString = {
        toLocaleString(locales, options) {
          return formatWith(locales, options, valueOf.call(this));
        },
      }.toLocaleString;
      Object.defineProperty(toLocaleString, 'length', { value: 0 });
      Object.defineProperty(proto, 'toLocaleString', { configurable: true, writable: true, enumerable: false, value: toLocaleString });
    };
    patch(Number.prototype, Number.prototype.valueOf);
    if (typeof BigInt === 'function') patch(BigInt.prototype, BigInt.prototype.valueOf);
  }

  // --- Intl.PluralRules -----------------------------------------------------
  //
  // The digit options are NumberFormat's, and the number is rounded by them before its form is
  // chosen (1.0004 is "one" in English, 1.5 is not); the rules themselves are in Rust, next to the
  // number data (modules/intl/number.rs).

  const pluralRulesSlots = new WeakMap();

  function pluralRulesSlot(object, method) {
    const slot = typeof object === 'object' && object !== null ? pluralRulesSlots.get(object) : undefined;
    if (slot === undefined) {
      throw typeError('Method Intl.PluralRules.prototype.' + method + ' called on incompatible receiver');
    }
    return slot;
  }

  // The plural rules are a language's, so the locale they resolve to is the language alone, as
  // in V8 ("en-US" resolves to "en"); a language without rules here is the default locale.
  const PLURAL_LANGUAGES = ['en', 'de', 'fr', 'es', 'sv', 'ja', 'zh'];

  function pluralLocale(list) {
    for (const tag of list) {
      const language = tag.split('-')[0].toLowerCase();
      if (PLURAL_LANGUAGES.includes(language)) return language;
    }
    return defaultLocale('LC_NUMERIC');
  }

  function PluralRules(locales, options) {
    if (new.target === undefined) throw typeError("Constructor Intl.PluralRules requires 'new'");
    const list = localeList(locales);
    if (options === undefined) options = {};
    else if (options === null) throw typeError('Cannot convert undefined or null to object');
    else options = Object(options);
    getOption(options, 'localeMatcher', 'string', ['lookup', 'best fit'], 'best fit');
    const type = getOption(options, 'type', 'string', ['cardinal', 'ordinal'], 'cardinal');
    const resolved = { locale: pluralLocale(list), type };
    const digits = digitOptions(options, resolved, 0, 3, 'standard');
    resolved.pluralCategories = JSON.parse(__intl_plural_categories(resolved.locale, type === 'ordinal'));
    resolved.roundingIncrement = digits.roundingIncrement;
    resolved.roundingMode = digits.roundingMode;
    resolved.roundingPriority = digits.roundingPriority;
    resolved.trailingZeroDisplay = digits.trailingZeroDisplay;
    const render = JSON.stringify(Object.assign({}, resolved, { pluralCategories: undefined, roundingType: digits.roundingType }));
    pluralRulesSlots.set(this, { resolved, render });
  }
  Object.defineProperty(PluralRules, 'length', { value: 0 });

  function selectPlural(slot, n) {
    return __intl_plural(n, slot.render);
  }

  Object.defineProperties(PluralRules.prototype, {
    select: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function select(value) {
        const slot = pluralRulesSlot(this, 'select');
        return selectPlural(slot, +value);
      },
    },
    selectRange: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function selectRange(start, end) {
        const slot = pluralRulesSlot(this, 'selectRange');
        if (start === undefined) throw typeError('Invalid startRange : undefined');
        if (end === undefined) throw typeError('Invalid endRange : undefined');
        const x = +start;
        const y = +end;
        if (Number.isNaN(x)) throw rangeError('Invalid startRange : NaN');
        if (Number.isNaN(y)) throw rangeError('Invalid endRange : NaN');
        return __intl_plural_range(slot.resolved.locale, selectPlural(slot, x), selectPlural(slot, y));
      },
    },
    resolvedOptions: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function resolvedOptions() {
        const resolved = Object.assign({}, pluralRulesSlot(this, 'resolvedOptions').resolved);
        resolved.pluralCategories = resolved.pluralCategories.slice();
        return resolved;
      },
    },
    [Symbol.toStringTag]: { configurable: true, value: 'Intl.PluralRules' },
  });
  Object.defineProperty(PluralRules, 'supportedLocalesOf', {
    configurable: true,
    writable: true,
    enumerable: false,
    value: function supportedLocalesOf(locales) {
      return localeList(locales).slice();
    },
  });

  // --- Intl.Segmenter ------------------------------------------------------
  //
  // The boundaries are UAX #29's, found in Rust (modules/intl/segment.rs) a batch at a time:
  // __intl_segment(granularity, string, start) hands back the ends of the segments that start at
  // `start`, as many as one window of the string settles. Iterating never cuts the whole string
  // up front. A word segment's end comes doubled, plus one when the word is word-like.

  const GRANULARITIES = ['grapheme', 'word', 'sentence'];
  const segmenterSlots = new WeakMap();
  const segmentsSlots = new WeakMap();
  const segmentIteratorSlots = new WeakMap();
  const IteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));

  function segmentData(input, start, end, granularity, wordLike) {
    const data = { segment: input.slice(start, end), index: start, input };
    if (granularity === 'word') data.isWordLike = wordLike;
    return data;
  }

  function Segmenter(locales, options) {
    if (new.target === undefined) throw typeError("Constructor Intl.Segmenter requires 'new'");
    const list = localeList(locales);
    if (options === undefined) options = Object.create(null);
    else if (options === null || (typeof options !== 'object' && typeof options !== 'function')) {
      throw typeError('Options must be an object');
    }
    getOption(options, 'localeMatcher', 'string', ['lookup', 'best fit'], 'best fit');
    const granularity = options.granularity === undefined ? 'grapheme' : String(options.granularity);
    if (!GRANULARITIES.includes(granularity)) {
      throw rangeError('Value ' + granularity + ' out of range for Intl.Segmenter options property granularity');
    }
    const locale = list.length ? list[0] : defaultLocale('LC_CTYPE');
    segmenterSlots.set(this, { locale, granularity });
  }
  Object.defineProperty(Segmenter, 'length', { value: 0 });

  function segmenterSlot(object, method) {
    const slot = typeof object === 'object' && object !== null ? segmenterSlots.get(object) : undefined;
    if (slot === undefined) throw typeError('Method Intl.Segmenter.prototype.' + method + ' called on incompatible receiver');
    return slot;
  }

  // %SegmentsPrototype%: what segment() returns. It has no constructor of its own.
  const SegmentsPrototype = {
    containing(index) {
      const slot = segmentsSlots.get(this);
      if (slot === undefined) throw typeError('Method %Segments.prototype%.containing called on incompatible receiver');
      let n = Number(index);
      n = Number.isNaN(n) ? 0 : Math.trunc(n);
      if (n < 0 || n >= slot.input.length) return undefined;
      const found = JSON.parse(__intl_segment_containing(slot.granularity, slot.input, n));
      if (found === null) return undefined;
      const [start, code] = found;
      const word = slot.granularity === 'word';
      const end = word ? Math.floor(code / 2) : code;
      return segmentData(slot.input, start, end, slot.granularity, word && (code & 1) === 1);
    },
    [Symbol.iterator]() {
      const slot = segmentsSlots.get(this);
      if (slot === undefined) throw typeError('Method %Segments.prototype%[@@iterator] called on incompatible receiver');
      const iterator = Object.create(SegmentIteratorPrototype);
      segmentIteratorSlots.set(iterator, { input: slot.input, granularity: slot.granularity, position: 0, ends: [], next: 0 });
      return iterator;
    },
  };
  for (const name of ['containing', Symbol.iterator]) {
    Object.defineProperty(SegmentsPrototype, name, { enumerable: false });
  }
  Object.defineProperty(SegmentsPrototype[Symbol.iterator], 'name', { value: '[Symbol.iterator]' });

  // %SegmentIteratorPrototype%: one batch of ends at a time, fetched when the last runs out.
  const SegmentIteratorPrototype = Object.create(IteratorPrototype);
  Object.defineProperty(SegmentIteratorPrototype, 'next', {
    configurable: true,
    writable: true,
    enumerable: false,
    value: function next() {
      const slot = segmentIteratorSlots.get(this);
      if (slot === undefined) throw typeError('Method %SegmentIterator.prototype%.next called on incompatible receiver');
      if (slot.next >= slot.ends.length) {
        if (slot.position >= slot.input.length) return { value: undefined, done: true };
        slot.ends = JSON.parse(__intl_segment(slot.granularity, slot.input, slot.position));
        slot.next = 0;
        if (slot.ends.length === 0) {
          slot.position = slot.input.length;
          return { value: undefined, done: true };
        }
      }
      const code = slot.ends[slot.next++];
      const word = slot.granularity === 'word';
      const end = word ? Math.floor(code / 2) : code;
      const start = slot.position;
      slot.position = end;
      return { value: segmentData(slot.input, start, end, slot.granularity, word && code % 2 === 1), done: false };
    },
  });
  Object.defineProperty(SegmentIteratorPrototype, Symbol.toStringTag, { configurable: true, value: 'Segmenter String Iterator' });

  Object.defineProperties(Segmenter.prototype, {
    resolvedOptions: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function resolvedOptions() {
        const slot = segmenterSlot(this, 'resolvedOptions');
        return { locale: slot.locale, granularity: slot.granularity };
      },
    },
    segment: {
      configurable: true,
      writable: true,
      enumerable: false,
      value: function segment(string) {
        const slot = segmenterSlot(this, 'segment');
        const segments = Object.create(SegmentsPrototype);
        segmentsSlots.set(segments, { input: String(string), granularity: slot.granularity });
        return segments;
      },
    },
    [Symbol.toStringTag]: { configurable: true, value: 'Intl.Segmenter' },
  });
  Object.defineProperty(Segmenter, 'supportedLocalesOf', {
    configurable: true,
    writable: true,
    enumerable: false,
    value: function supportedLocalesOf(locales) {
      return localeList(locales).slice();
    },
  });

  // --- the namespace --------------------------------------------------------

  const Intl = {
    DateTimeFormat,
    NumberFormat,
    PluralRules,
    Segmenter,
    supportedValuesOf(key) {
      const text = String(key);
      if (text === 'timeZone') return allZones.slice();
      if (text === 'calendar') return ['gregory'];
      if (text === 'numberingSystem') return ['latn'];
      if (text === 'collation') return [];
      if (text === 'currency') return JSON.parse(__intl_currencies());
      if (text === 'unit') return [];
      const error = new RangeError('Invalid key: ' + text);
      error.name = 'RangeError';
      throw error;
    },
    getCanonicalLocales(locales) {
      return localeList(locales);
    },
  };
  Intl.DateTimeFormat.prototype.constructor = DateTimeFormat;
  Intl.DateTimeFormat.supportedLocalesOf = function (locales) {
    return supportedLocalesOf(localeList(locales));
  };
  Object.defineProperty(Intl, Symbol.toStringTag, { value: 'Intl' });

  globalThis.Intl = Intl;
  patchDate();
  patchNumbers();
})();
