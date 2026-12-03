// Regenerates runtime/src/modules/intl/date_data.rs.
//
//     node scripts/gen-intl-dates.mjs        (about a minute and a half)
//     ONLY=sv-SE node scripts/gen-intl-dates.mjs   (one locale, checked, nothing written)
//
// The CLDR facts a DateTimeFormat needs are read back out of the Intl of the Node running this
// script (ICU and CLDR): the month and weekday names, the day periods, the GMT offset format, the
// hour cycles, the style patterns, and the pattern ICU's skeleton matching picks for every
// combination of fields an options bag can name. A pattern is recovered from formatToParts: each
// part is matched against the pattern letters that render it the same way on several instants,
// and where more than one does (names that coincide), against what resolvedOptions reports.
//
// A time is kept per hour cycle only where the h11/h24 pattern is not the h12/h23 one with the
// letter changed. A date and a time together are the date pattern and the time pattern joined; the
// join depends on how wordy the date is, and the combinations the join does not reproduce are kept
// whole. The styles are kept whole, per hour cycle. Before writing, every combination (in every
// hour cycle) is rendered from the table and compared with Node's formatToParts, and its hour
// cycle and reported fields with Node's resolvedOptions; a single difference stops the script.

import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const TARGET = fileURLToPath(new URL('../runtime/src/modules/intl/date_data.rs', import.meta.url));

// Locale tag, Rust name. The lookup in cldr_data.rs decides which tag answers which request.
const LOCALES = [
  ['en-US', 'EN_US'],
  ['en-GB', 'EN_GB'],
  ['de-DE', 'DE'],
  ['fr-FR', 'FR'],
  ['es-ES', 'ES'],
  ['sv-SE', 'SV'],
  ['ja-JP', 'JA'],
  ['zh-CN', 'ZH'],
];

// The instants a pattern is recovered from and checked on: every field takes a value that tells
// its numeric widths apart on at least one of them, and both halves of the day are present.
const SAMPLES = [
  Date.UTC(2026, 2, 5, 9, 7, 8),
  Date.UTC(2026, 9, 18, 21, 30, 45),
  Date.UTC(2027, 11, 31, 0, 0, 0),
  Date.UTC(2026, 4, 1, 12, 5, 9),
  Date.UTC(2009, 0, 11, 23, 59, 1),
  Date.UTC(2026, 6, 22, 15, 45, 30),
  Date.UTC(2026, 1, 28, 6, 1, 2),
  Date.UTC(2026, 7, 9, 18, 20, 59),
  Date.UTC(2026, 3, 14, 3, 33, 33),
  Date.UTC(2026, 5, 6, 10, 10, 10),
  Date.UTC(2026, 8, 30, 13, 13, 13),
  Date.UTC(2026, 10, 25, 11, 11, 11),
];

const WEEKDAY = { narrow: 'EEEEE', short: 'E', long: 'EEEE' };
const YEAR = { numeric: 'y', '2-digit': 'yy' };
const MONTH = { numeric: 'M', '2-digit': 'MM', short: 'MMM', long: 'MMMM', narrow: 'MMMMM' };
const DAY = { numeric: 'd', '2-digit': 'dd' };
const NUMERIC = (letter) => ({ numeric: letter, '2-digit': letter + letter });
const ZONE = {
  short: 'z',
  long: 'zzzz',
  shortOffset: 'O',
  longOffset: 'OOOO',
  shortGeneric: 'v',
  longGeneric: 'vvvv',
};
const STYLES = ['full', 'long', 'medium', 'short'];
const COMMON_DATES = new Set(['yMd', 'yMMdd', 'yyMMdd', 'yMMMd', 'yMMMMd', 'EEEEyMMMMd', 'EyMMMd', 'Md', 'MMdd', 'MMMd', 'yM', 'yMMM', 'E', 'd']);

const rust = (text) =>
  '"' +
  [...text]
    .map((c) => {
      const code = c.codePointAt(0);
      if (c === '"' || c === '\\') return '\\' + c;
      if (code < 0x20 || code > 0x7e) return '\\u{' + code.toString(16) + '}';
      return c;
    })
    .join('') +
  '"';

const utc = (tag, options) => new Intl.DateTimeFormat(tag, { timeZone: 'UTC', ...options });

function partOf(tag, options, time, type) {
  return utc(tag, options).formatToParts(time).find((p) => p.type === type).value;
}

// --- the names ----------------------------------------------------------------------------------

function names(tag) {
  const months = (options, extra) =>
    Array.from({ length: 12 }, (_, m) => partOf(tag, { ...extra, ...options }, Date.UTC(2026, m, 15, 12), 'month'));
  // 2026-02-01 is a Sunday: the weekday tables are Sunday first.
  const days = (options, extra) =>
    Array.from({ length: 7 }, (_, d) => partOf(tag, { ...extra, ...options }, Date.UTC(2026, 1, 1 + d, 12), 'weekday'));
  const inDate = { day: 'numeric' };
  const inFullDate = { year: 'numeric', month: 'long', day: 'numeric' };
  return {
    months: [
      months({ month: 'long' }, inDate),
      months({ month: 'short' }, inDate),
      months({ month: 'narrow' }, inDate),
      months({ month: 'long' }),
      months({ month: 'short' }),
      months({ month: 'narrow' }),
    ],
    days: [
      days({ weekday: 'long' }, inFullDate),
      days({ weekday: 'short' }, inFullDate),
      days({ weekday: 'narrow' }, inFullDate),
      days({ weekday: 'long' }),
      days({ weekday: 'short' }),
      days({ weekday: 'narrow' }),
    ],
    // The GMT offset format: "GMT" or "UTC", and the minus sign it writes ("-" or U+2212).
    ...gmtFormat(tag),
    am: partOf(tag, { hour: 'numeric', hour12: true }, Date.UTC(2026, 0, 1, 9), 'dayPeriod'),
    pm: partOf(tag, { hour: 'numeric', hour12: true }, Date.UTC(2026, 0, 1, 21), 'dayPeriod'),
  };
}

function gmtFormat(tag) {
  const zone = (timeZone, timeZoneName) =>
    new Intl.DateTimeFormat(tag, { timeZone, timeZoneName }).formatToParts(0).find((p) => p.type === 'timeZoneName').value;
  const west = zone('America/New_York', 'longOffset');
  const match = /^(\D+)(\D)05:00$/.exec(west);
  if (!match) throw new Error(`${tag}: an offset that is not prefix, sign, hours: ${west}`);
  const [, gmt, minus] = match;
  const expected = [`${gmt}+8`, `${gmt}+5:30`, `${gmt}+0`, `${gmt}+00:00`, `${gmt}${minus}3:30`];
  const got = [zone('Asia/Shanghai', 'shortOffset'), zone('Asia/Kolkata', 'shortOffset'), zone('UTC', 'shortOffset'), zone('UTC', 'longOffset'), zone('America/St_Johns', 'shortOffset')];
  if (JSON.stringify(got) !== JSON.stringify(expected)) throw new Error(`${tag}: offsets ${got} != ${expected}`);
  return { gmt, minus };
}

// --- a pattern, rendered ------------------------------------------------------------------------
//
// The same rules the Rust renderer (cldr_data.rs, format_pattern) follows; the zone is whatever
// Node rendered for it, since zone names are not what this table is about.

function fields(time) {
  const d = new Date(time);
  return {
    year: d.getUTCFullYear(),
    month: d.getUTCMonth(),
    day: d.getUTCDate(),
    weekday: d.getUTCDay(),
    hour: d.getUTCHours(),
    minute: d.getUTCMinutes(),
    second: d.getUTCSeconds(),
  };
}

const pad = (value, width) => (width >= 2 ? String(value).padStart(2, '0') : String(value));

function renderLetters(letter, width, f, data, zone) {
  switch (letter) {
    case 'y':
      return width === 2 ? String(f.year % 100).padStart(2, '0') : String(f.year);
    case 'M':
    case 'L': {
      if (width <= 2) return pad(f.month + 1, width);
      const base = letter === 'L' ? 3 : 0;
      return data.months[base + (width === 3 ? 1 : width === 5 ? 2 : 0)][f.month];
    }
    case 'd':
      return pad(f.day, width);
    case 'E':
    case 'c': {
      const base = letter === 'c' ? 3 : 0;
      return data.days[base + (width === 5 ? 2 : width === 4 ? 0 : 1)][f.weekday];
    }
    case 'a':
      return f.hour < 12 ? data.am : data.pm;
    case 'h':
      return pad(f.hour % 12 === 0 ? 12 : f.hour % 12, width);
    case 'H':
      return pad(f.hour, width);
    case 'K':
      return pad(f.hour % 12, width);
    case 'k':
      return pad(f.hour === 0 ? 24 : f.hour, width);
    case 'm':
      return pad(f.minute, width);
    case 's':
      return pad(f.second, width);
    case 'z':
    case 'O':
    case 'v':
      return zone;
    default:
      throw new Error('no letter ' + letter);
  }
}

function render(pattern, time, data, zone) {
  const f = fields(time);
  let out = '';
  for (let i = 0; i < pattern.length; ) {
    const c = pattern[i];
    if (c === "'") {
      if (pattern[i + 1] === "'") {
        out += "'";
        i += 2;
        continue;
      }
      const end = pattern.indexOf("'", i + 1);
      out += pattern.slice(i + 1, end);
      i = end + 1;
      continue;
    }
    if (/[A-Za-z]/.test(c)) {
      let j = i;
      while (pattern[j] === c) j++;
      out += renderLetters(c, j - i, f, data, zone);
      i = j;
      continue;
    }
    out += c;
    i++;
  }
  return out;
}

// --- a pattern, recovered -----------------------------------------------------------------------

const CANDIDATES = {
  year: ['y', 'yy'],
  month: ['M', 'MM', 'MMM', 'MMMM', 'MMMMM', 'L', 'LL', 'LLL', 'LLLL', 'LLLLL'],
  day: ['d', 'dd'],
  weekday: ['E', 'EEEE', 'EEEEE', 'ccc', 'cccc', 'ccccc'],
  minute: ['m', 'mm'],
  second: ['s', 'ss'],
  dayPeriod: ['a'],
};

function quoteLiteral(text) {
  if (!/[A-Za-z']/.test(text)) return text;
  return "'" + text.replace(/'/g, "''") + "'";
}

// The options resolvedOptions reports for a pattern: V8 looks for each option's letter groups,
// longest first, anywhere in the pattern, quoted text included. cldr_data.rs (resolved_fields)
// does the same; the table spells a short weekday "E" where ICU has "EEE", which is put back.
const REPORTED = [
  ['weekday', [['EEEEE', 'narrow'], ['EEEE', 'long'], ['EEE', 'short'], ['ccccc', 'narrow'], ['cccc', 'long'], ['ccc', 'short']]],
  ['era', [['GGGGG', 'narrow'], ['GGGG', 'long'], ['GGG', 'short']]],
  ['year', [['yy', '2-digit'], ['y', 'numeric']]],
  ['month', [['MMMMM', 'narrow'], ['MMMM', 'long'], ['MMM', 'short'], ['MM', '2-digit'], ['M', 'numeric'], ['LLLLL', 'narrow'], ['LLLL', 'long'], ['LLL', 'short'], ['LL', '2-digit'], ['L', 'numeric']]],
  ['day', [['dd', '2-digit'], ['d', 'numeric']]],
  ['dayPeriod', [['BBBBB', 'narrow'], ['bbbbb', 'narrow'], ['BBBB', 'long'], ['bbbb', 'long'], ['B', 'short'], ['b', 'short']]],
  ['hour', [['HH', '2-digit'], ['H', 'numeric'], ['hh', '2-digit'], ['h', 'numeric'], ['kk', '2-digit'], ['k', 'numeric'], ['KK', '2-digit'], ['K', 'numeric']]],
  ['minute', [['mm', '2-digit'], ['m', 'numeric']]],
  ['second', [['ss', '2-digit'], ['s', 'numeric']]],
  ['fractionalSecondDigits', [['SSS', 3], ['SS', 2], ['S', 1]]],
  ['timeZoneName', [['zzzz', 'long'], ['z', 'short'], ['OOOO', 'longOffset'], ['O', 'shortOffset'], ['vvvv', 'longGeneric'], ['v', 'shortGeneric']]],
];

function reported(pattern) {
  let view = '';
  let quoted = false;
  for (let i = 0; i < pattern.length; ) {
    const c = pattern[i];
    if (c === "'") {
      quoted = !quoted;
      i++;
      continue;
    }
    let j = i;
    while (pattern[j] === c) j++;
    const width = !quoted && (c === 'E' || c === 'c') ? Math.max(3, j - i) : j - i;
    view += c.repeat(width);
    i = j;
  }
  const out = {};
  for (const [name, pairs] of REPORTED) {
    const hit = pairs.find(([letters]) => view.includes(letters));
    if (hit) out[name] = hit[1];
  }
  return out;
}

const FIELD_NAMES = REPORTED.map(([name]) => name);
function nodeReported(formatter) {
  const resolved = formatter.resolvedOptions();
  return Object.fromEntries(FIELD_NAMES.filter((n) => resolved[n] !== undefined).map((n) => [n, resolved[n]]));
}

// The pattern behind a formatter, from its parts on every sample.
function recover(tag, options, data) {
  const formatter = utc(tag, options);
  const hc = formatter.resolvedOptions().hourCycle;
  const runs = SAMPLES.map((time) => formatter.formatToParts(time));
  const shape = runs[0];
  // Each piece of the pattern is a list of the letter groups that render it; more than one when
  // the names coincide (a month in a date and standing alone, a narrow and a short weekday in ja).
  const pieces = [];
  shape.forEach((part, index) => {
    for (const run of runs) {
      if (run.length !== shape.length || run[index].type !== part.type) {
        throw new Error(`${tag} ${JSON.stringify(options)}: the parts change shape between samples`);
      }
    }
    if (part.type === 'literal') {
      for (const run of runs) {
        if (run[index].value !== part.value) throw new Error(`${tag} ${JSON.stringify(options)}: a literal changes`);
      }
      pieces.push([quoteLiteral(part.value)]);
      return;
    }
    if (part.type === 'timeZoneName') {
      pieces.push([ZONE[options.timeZoneName] ?? (options.timeStyle === 'full' ? 'zzzz' : 'z')]);
      return;
    }
    let candidates = CANDIDATES[part.type];
    if (part.type === 'hour') candidates = [HOUR_LETTER[hc], HOUR_LETTER[hc].repeat(2)];
    if (!candidates) throw new Error(`${tag} ${JSON.stringify(options)}: part ${part.type}`);
    const fits = candidates.filter((letters) =>
      runs.every((run, s) => renderLetters(letters[0], letters.length, fields(SAMPLES[s]), data, '') === run[index].value),
    );
    if (!fits.length) {
      throw new Error(`${tag} ${JSON.stringify(options)}: nothing renders ${part.type} ${JSON.stringify(part.value)}`);
    }
    pieces.push(fits);
  });
  // The first choice that reports what Node reports: V8 reads resolvedOptions off the pattern, so
  // that is what tells the coinciding letter groups apart.
  const want = options.dateStyle || options.timeStyle ? null : JSON.stringify(nodeReported(formatter));
  const choose = (at, prefix) => {
    if (at === pieces.length) return want === null || JSON.stringify(reported(prefix)) === want ? prefix : null;
    for (const piece of pieces[at]) {
      const found = choose(at + 1, prefix + piece);
      if (found !== null) return found;
    }
    return null;
  };
  const pattern = choose(0, '');
  if (pattern === null) {
    throw new Error(`${tag} ${JSON.stringify(options)}: no pattern reports ${want} (${esc(pieces.map((p) => p[0]).join(''))})`);
  }
  return pattern;
}

// --- the combinations ---------------------------------------------------------------------------

function* choices(table) {
  yield [undefined, ''];
  for (const [value, letters] of Object.entries(table)) yield [value, letters];
}

// Every date-only bag: weekday, year, month, day.
function dateBags() {
  const out = [];
  for (const [weekday, w] of choices(WEEKDAY))
    for (const [year, y] of choices(YEAR))
      for (const [month, m] of choices(MONTH))
        for (const [day, d] of choices(DAY)) {
          const key = w + y + m + d;
          if (!key) continue;
          out.push({ key, options: clean({ weekday, year, month, day }) });
        }
  return out;
}

// Every time-only bag: hour, minute, second, zone name. A bag with an hour is made once per hour
// cycle (the key carries the cycle's letter: H h23, h h12, K h11, k h24), since what ICU's
// skeleton matching picks can depend on it.
const CYCLE_OF = { H: 'h23', h: 'h12', K: 'h11', k: 'h24' };
const HOUR_LETTER = { h11: 'K', h12: 'h', h23: 'H', h24: 'k' };
// The order the style tables are kept in, one row per hour cycle.
const STYLE_CYCLES = ['h23', 'h12', 'h11', 'h24'];
const BASE_LETTER = { H: 'H', h: 'h', K: 'h', k: 'H' };

function timeBags(letters = ['H', 'h', 'K', 'k'], zones = true) {
  const out = [];
  for (const letter of letters)
    for (const [hour, h] of choices(NUMERIC(letter)))
      for (const [minute, mi] of choices(NUMERIC('m')))
        for (const [second, s] of choices(NUMERIC('s')))
          for (const [timeZoneName, z] of choices(zones ? ZONE : {})) {
            if (letter !== 'H' && !hour) continue;
            const key = h + mi + s + z;
            if (!key) continue;
            out.push({ key, options: clean({ hour, minute, second, timeZoneName, hourCycle: hour ? CYCLE_OF[letter] : undefined }) });
          }
  return out;
}

function clean(options) {
  return Object.fromEntries(Object.entries(options).filter(([, v]) => v !== undefined));
}

// How wordy a date is decides the join: a long month with a weekday is "full", a long month
// "long", a short month "medium", anything else "short". Matches ICU's DateTimePatternGenerator.
function level(key) {
  const month = (key.match(/M+/) ?? [''])[0].length;
  const weekday = (key.match(/E+/) ?? [''])[0].length;
  if (month === 4 && weekday === 4) return 0;
  if (month === 4) return 1;
  if (month === 3) return 2;
  return 3;
}

function join(template, date, time) {
  return template.replace('{1}', () => date).replace('{0}', () => time);
}

// The join a pair uses, recovered from the patterns on either side of it.
function joinBetween(whole, date, time) {
  if (whole.startsWith(date) && whole.endsWith(time) && whole.length >= date.length + time.length) {
    return '{1}' + whole.slice(date.length, whole.length - time.length) + '{0}';
  }
  if (whole.startsWith(time) && whole.endsWith(date) && whole.length >= date.length + time.length) {
    return '{0}' + whole.slice(time.length, whole.length - date.length) + '{1}';
  }
  return null;
}

// The hour letters of a pattern, outside its quoted text, made the cycle's.
function swapHour(pattern, letter) {
  return pattern.replace(/('[^']*')|[hHkK]/g, (match, quoted) => quoted ?? letter);
}

const isZoneOnly = (key) => !/[hHkKms]/.test(key);
const baseKey = (key) => key.replace(/[Kk]/g, (c) => BASE_LETTER[c]);
const hourLetter = (key) => (key.match(/[hHkK]/) ?? [''])[0];

// The lookups the Rust side makes (cldr_data.rs), over the table as written.
function timePattern(table, key) {
  if (table.times.has(key)) return table.times.get(key);
  const letter = hourLetter(key);
  return swapHour(table.times.get(baseKey(key)), letter);
}

function patternFor(table, dateKey, timeKey) {
  if (!timeKey) return table.dates.get(dateKey);
  if (!dateKey) return timePattern(table, timeKey);
  let whole = table.mixed.get(dateKey + timeKey);
  if (whole !== undefined) return whole;
  whole = table.mixed.get(dateKey + baseKey(timeKey));
  if (whole !== undefined) return swapHour(whole, hourLetter(timeKey));
  return join(table.joins[level(dateKey)], table.dates.get(dateKey), timePattern(table, timeKey));
}

function localeData(tag, name) {
  const data = names(tag);
  const cycle = (options) => utc(tag, { hour: 'numeric', ...options }).resolvedOptions().hourCycle;
  const defaultCycle = cycle({});
  const twelveCycle = cycle({ hour12: true });
  const twentyFourCycle = cycle({ hour12: false });

  const dates = new Map(dateBags().map((bag) => [bag.key, recover(tag, bag.options, data)]));
  // A zone name alone is not a time Intl renders (it adds the default date); its pattern is the
  // zone letters, which is what a date joins with.
  const allTimes = new Map(
    timeBags().map((bag) => [bag.key, isZoneOnly(bag.key) ? bag.key : recover(tag, bag.options, data)]),
  );
  // The h11 and h24 patterns are the h12 and h23 ones with the letter changed, except where
  // they are not; only those are kept.
  const times = new Map();
  for (const [key, pattern] of allTimes) {
    const letter = hourLetter(key);
    if (letter === 'K' || letter === 'k') {
      if (swapHour(allTimes.get(baseKey(key)), letter) === pattern) continue;
    }
    times.set(key, pattern);
  }

  const dateStyles = STYLES.map((style) => recover(tag, { dateStyle: style }, data));
  const timeStyles = STYLE_CYCLES.map((hourCycle) => STYLES.map((style) => recover(tag, { timeStyle: style, hourCycle }, data)));
  // A date style and a time style together are kept whole, per clock: the join is not always the
  // date and the time side by side (ja re-derives the date for a clock that is not its default).
  const stylePairs = STYLE_CYCLES.map((hourCycle) =>
    STYLES.map((dateStyle) => STYLES.map((timeStyle) => recover(tag, { dateStyle, timeStyle, hourCycle }, data))),
  );

  // The joins a skeleton uses, one per level, recovered from the date-and-time bags; a bag the
  // level's join does not reproduce is kept whole. Every date is tried with every time without a
  // zone name, and the common dates with the times with one too.
  const votes = [new Map(), new Map(), new Map(), new Map()];
  const mixedBags = [];
  for (const date of dateBags())
    for (const time of timeBags(['H', 'h', 'K', 'k'], COMMON_DATES.has(date.key))) {
      const options = { ...date.options, ...time.options };
      const whole = recover(tag, options, data);
      mixedBags.push({ dateKey: date.key, timeKey: time.key, whole, options });
      if (baseKey(time.key) !== time.key) continue;
      const j = joinBetween(whole, dates.get(date.key), times.get(time.key));
      if (j) votes[level(date.key)].set(j, (votes[level(date.key)].get(j) ?? 0) + 1);
    }
  const joins = votes.map((counts, index) => {
    let best = null;
    for (const [j, count] of counts) if (!best || count > best[1]) best = [j, count];
    if (!best) throw new Error(`${tag}: no join at level ${index}`);
    return best[0];
  });
  // The h12 and h23 bags first: an h11 or h24 bag is kept only when what the lookup would make
  // of the others is not it.
  const mixed = new Map();
  const partial = { dates, times, joins, mixed };
  for (const pass of [false, true])
    for (const m of mixedBags) {
      if ((baseKey(m.timeKey) !== m.timeKey) !== pass) continue;
      if (patternFor(partial, m.dateKey, m.timeKey) !== m.whole) mixed.set(m.dateKey + m.timeKey, m.whole);
    }

  const table = { data, dates, times, joins, mixed, dateStyles, timeStyles, stylePairs, defaultCycle, twelveCycle, twentyFourCycle };
  check(tag, table, mixedBags);
  console.error(`${tag}: ${dates.size} dates, ${times.size} times, ${mixed.size} mixed kept whole`);

  const t = (list) => `[${list.map(rust).join(', ')}]`;
  const sorted = (entries) =>
    [...entries]
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([k, v]) => `(${rust(k)}, ${rust(v)})`)
      .join(',\n        ');
  return `#[rustfmt::skip]
pub(super) static ${name}: DateLocale = DateLocale {
    months: [
        ${data.months.map(t).join(',\n        ')},
    ],
    days: [
        ${data.days.map(t).join(',\n        ')},
    ],
    gmt: ${rust(data.gmt)},
    minus: ${rust(data.minus)},
    am: ${rust(data.am)},
    pm: ${rust(data.pm)},
    hour_cycle: ${rust(defaultCycle)},
    hour_cycle_12: ${rust(twelveCycle)},
    hour_cycle_24: ${rust(twentyFourCycle)},
    date_styles: ${t(dateStyles)},
    time_styles: [
        ${timeStyles.map(t).join(',\n        ')},
    ],
    style_pairs: [
        ${stylePairs.map((byDate) => `[${byDate.map(t).join(', ')}]`).join(',\n        ')},
    ],
    joins: ${t(joins)},
    dates: &[
        ${sorted(dates)},
    ],
    times: &[
        ${sorted(times)},
    ],
    mixed: &[
        ${sorted(mixed)},
    ],
};
`;
}

// --- the check ----------------------------------------------------------------------------------
//
// What the Rust side does, done here on every combination: resolve the hour cycle, pick the
// pattern, render. Any difference from Node stops the script.

const esc = (t) => JSON.stringify(t).replace(/[^\x20-\x7e]/g, (c) => '\\u' + c.codePointAt(0).toString(16));

function resolveCycle(table, options) {
  if (options.hour12 !== undefined) return options.hour12 ? table.twelveCycle : table.twentyFourCycle;
  return options.hourCycle ?? table.defaultCycle;
}

// What a formatter renders: its parts, joined. format() is the same text with every U+202F made a
// plain space (V8 does that for format alone, not for formatToParts); that is checked here too.
function expect(formatter, time) {
  const whole = formatter.formatToParts(time).map((p) => p.value).join('');
  if (formatter.format(time) !== whole.replace(/ /g, ' ')) throw new Error('format() is not the parts: ' + esc(whole));
  return whole;
}

const CYCLES = [{}, { hour12: true }, { hour12: false }, { hourCycle: 'h11' }, { hourCycle: 'h12' }, { hourCycle: 'h23' }, { hourCycle: 'h24' }];

function check(tag, table, mixedBags) {
  let failures = 0;
  const zoneValue = (formatter, time) => formatter.formatToParts(time).find((p) => p.type === 'timeZoneName')?.value ?? '';
  const compare = (options, pattern) => {
    const formatter = utc(tag, options);
    // The hour cycle is reported when the pattern has an hour, and the fields as V8 reads them.
    const hasHour = /[hHkK]/.test(pattern.replace(/'[^']*'/g, ''));
    const cycle = hasHour ? resolveCycle(table, options) : undefined;
    if (formatter.resolvedOptions().hourCycle !== cycle && failures++ < 20) {
      console.error(`${tag} ${JSON.stringify(options)}: hourCycle ${cycle} != ${formatter.resolvedOptions().hourCycle}`);
    }
    if (!options.dateStyle && !options.timeStyle) {
      const got = JSON.stringify(reported(pattern));
      const want = JSON.stringify(nodeReported(formatter));
      if (got !== want && failures++ < 20) console.error(`${tag} ${JSON.stringify(options)}: reports ${got} != ${want} (${esc(pattern)})`);
    }
    for (const time of SAMPLES) {
      const expected = expect(formatter, time);
      const got = render(pattern, time, table.data, zoneValue(formatter, time));
      if (got !== expected && failures++ < 20) {
        console.error(`${tag} ${JSON.stringify(options)}: ${esc(got)} != ${esc(expected)} (${esc(pattern)})`);
      }
    }
  };
  const timeKeyOf = (options, letter) =>
    (options.hour ? NUMERIC(letter)[options.hour] : '') +
    (options.minute ? NUMERIC('m')[options.minute] : '') +
    (options.second ? NUMERIC('s')[options.second] : '') +
    (options.timeZoneName ? ZONE[options.timeZoneName] : '');
  const dateKeyOf = (options) =>
    (options.weekday ? WEEKDAY[options.weekday] : '') +
    (options.year ? YEAR[options.year] : '') +
    (options.month ? MONTH[options.month] : '') +
    (options.day ? DAY[options.day] : '');
  const one = (bag, cycles) => {
    const base = { ...bag };
    delete base.hourCycle;
    for (const c of base.hour ? cycles : [{}]) {
      const options = { ...base, ...c };
      const letter = HOUR_LETTER[resolveCycle(table, options)];
      const timeKey = timeKeyOf(options, letter);
      // No date and no time field: the default date (year, month and day, numeric) is added.
      const dateKey = dateKeyOf(options) || (isZoneOnly(timeKey) ? 'yMd' : '');
      compare(options, patternFor(table, dateKey, timeKey));
    }
  };
  for (const bag of dateBags()) one(bag.options, [{}]);
  for (const bag of timeBags(['H'])) one(bag.options, CYCLES);
  for (const m of mixedBags) {
    if (m.options.hourCycle && m.options.hourCycle !== 'h23') continue;
    one(m.options, COMMON_DATES.has(m.dateKey) ? CYCLES : [{}, { hour12: true }, { hour12: false }, { hourCycle: 'h11' }, { hourCycle: 'h24' }]);
  }
  // The styles, alone and together, in every hour cycle.
  for (const [d, dateStyle] of [undefined, ...STYLES].entries())
    for (const [t, timeStyle] of [undefined, ...STYLES].entries()) {
      if (!dateStyle && !timeStyle) continue;
      for (const c of timeStyle ? CYCLES : [{}]) {
        const options = clean({ dateStyle, timeStyle, ...c });
        const letter = HOUR_LETTER[resolveCycle(table, options)];
        const at = STYLE_CYCLES.indexOf(CYCLE_OF[letter]);
        const pattern = !timeStyle
          ? table.dateStyles[d - 1]
          : !dateStyle
            ? table.timeStyles[at][t - 1]
            : table.stylePairs[at][d - 1][t - 1];
        compare(options, pattern);
      }
    }
  if (failures) throw new Error(`${tag}: ${failures} renderings differ from Node`);
}

let out = `//! The CLDR date data a DateTimeFormat renders from, for the locales cldr_data.rs carries.
//!
//! Generated by scripts/gen-intl-dates.mjs from the ICU in Node ${process.versions.node} (CLDR ${process.versions.cldr}).
//! Do not edit by hand: regenerate. The keys are skeletons, one letter group per option, in a
//! fixed order: weekday (E, EEEE, EEEEE), year (y, yy), month (M, MM, MMM, MMMM, MMMMM), day (d,
//! dd), hour (H/HH h23, h/hh h12, K/KK h11, k/kk h24), minute (m, mm), second (s, ss), zone name
//! (z, zzzz, O, OOOO, v, vvvv). A time key with K or k that is missing is its h or H pattern with
//! the hour letter changed; a date-and-time key that is missing from \`mixed\` is the date and the
//! time joined with the join for how wordy the date is.

use super::cldr_data::DateLocale;

`;
for (const [tag, name] of LOCALES.filter(([t]) => !process.env.ONLY || process.env.ONLY === t)) {
  out += localeData(tag, name) + '\n';
}
if (process.env.ONLY) process.exit(0);
writeFileSync(TARGET, out.trimEnd() + '\n');
console.log('wrote', TARGET);
