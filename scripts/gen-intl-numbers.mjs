// Regenerates the number section of runtime/src/modules/intl/cldr_data.rs.
//
//     node scripts/gen-intl-numbers.mjs
//
// The CLDR facts a NumberFormat needs are read back out of the Intl of the Node running this
// script (which is ICU and CLDR): the symbols, the grouping, the affix patterns for each style and
// sign, the currency symbols and names. Nothing is guessed by hand, so the table renders what Node
// renders for the locales and currencies it carries. The generated text replaces everything
// between the two GENERATED markers in cldr_data.rs; the rest of the file is hand written.

import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const TARGET = fileURLToPath(new URL('../runtime/src/modules/intl/cldr_data.rs', import.meta.url));
const BEGIN = '// --- BEGIN GENERATED NUMBER DATA (scripts/gen-intl-numbers.mjs) ---';
const END = '// --- END GENERATED NUMBER DATA ---';

// Locale tag, Rust name. The lookup in cldr_data.rs decides which tag answers which request.
const LOCALES = [
  ['en-US', 'NUM_EN_US'],
  ['en-GB', 'NUM_EN_GB'],
  ['en-IN', 'NUM_EN_IN'],
  ['de-DE', 'NUM_DE'],
  ['de-AT', 'NUM_DE_AT'],
  ['de-CH', 'NUM_DE_CH'],
  ['fr-FR', 'NUM_FR'],
  ['fr-CA', 'NUM_FR_CA'],
  ['fr-CH', 'NUM_FR_CH'],
  ['es-ES', 'NUM_ES'],
  ['es-MX', 'NUM_ES_MX'],
  ['sv-SE', 'NUM_SV'],
  ['ja-JP', 'NUM_JA'],
  ['zh-CN', 'NUM_ZH'],
  ['zh-TW', 'NUM_ZH_TW'],
];

// The currencies whose symbols and names the table carries. Any other well-formed code still
// formats: its symbol and its name are the code itself, which is what ICU falls back to as well.
const CURRENCIES = [
  'USD', 'EUR', 'JPY', 'GBP', 'CNY', 'INR', 'CHF', 'CAD', 'AUD', 'NZD', 'HKD', 'TWD', 'KRW',
  'SGD', 'SEK', 'NOK', 'DKK', 'PLN', 'CZK', 'HUF', 'RUB', 'BRL', 'MXN', 'ZAR', 'TRY', 'ILS',
  'THB', 'IDR', 'KWD', 'BHD',
];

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

function part(locale, options, value, type) {
  const found = new Intl.NumberFormat(locale, options).formatToParts(value).find((p) => p.type === type);
  return found ? found.value : '';
}

// A formatted value as a template: {n} for the number, {-} and {+} for the signs, {%} for the
// percent sign ({u} where it is a unit, in compact notation), {c} for the currency, and the literal text between them as it is.
function template(locale, options, value) {
  let out = '';
  let inNumber = false;
  for (const p of new Intl.NumberFormat(locale, options).formatToParts(value)) {
    if (['integer', 'group', 'decimal', 'fraction'].includes(p.type)) {
      if (!inNumber) out += '{n}';
      inNumber = true;
      continue;
    }
    inNumber = false;
    if (p.type === 'minusSign') out += '{-}';
    else if (p.type === 'plusSign') out += '{+}';
    else if (p.type === 'percentSign') out += '{%}';
    else if (p.type === 'unit') out += '{u}';
    else if (p.type === 'currency') out += '{c}';
    else if (p.type === 'literal') out += p.value;
    else throw new Error(`unexpected part ${p.type} in ${locale}`);
  }
  return out;
}

function triple(locale, options) {
  return [
    template(locale, options, 1),
    template(locale, options, -1),
    template(locale, { ...options, signDisplay: 'always' }, 1),
  ];
}

// The currency patterns are read with a currency whose symbol is a symbol, so that no currency
// spacing is mixed into the literal text: the renderer inserts that spacing itself.
function symbolCurrency(locale) {
  for (const code of ['EUR', 'USD', 'GBP', 'JPY', 'INR', 'MXN', 'CNY']) {
    const symbol = part(locale, { style: 'currency', currency: code }, 1, 'currency');
    if ([...symbol].length === 1 && /\p{Sc}/u.test(symbol)) return code;
  }
  throw new Error(`no symbol currency for ${locale}`);
}

// The group sizes a style's pattern carries: en-IN groups a decimal 3;2 but a currency 3;3.
function grouping(locale, options = {}) {
  const parts = new Intl.NumberFormat(locale, { ...options, useGrouping: 'always' })
    .formatToParts(1234567890123)
    .filter((p) => p.type === 'integer')
    .map((p) => p.value.length);
  return [parts[parts.length - 1], parts[parts.length - 2]];
}

function minGrouping(locale) {
  const [primary] = grouping(locale);
  const grouped = new Intl.NumberFormat(locale).formatToParts(10 ** primary).some((p) => p.type === 'group');
  return grouped ? 1 : 2;
}

function pluralNames(locale, code) {
  const categories = new Intl.PluralRules(locale).resolvedOptions().pluralCategories;
  const sample = { one: 1, other: 2, many: 1000000 };
  const names = {};
  for (const category of ['one', 'many', 'other']) {
    if (!categories.includes(category)) continue;
    names[category] = part(
      locale,
      { style: 'currency', currency: code, currencyDisplay: 'name', maximumFractionDigits: 0 },
      sample[category],
      'currency',
    );
  }
  const other = names.other;
  return [names.one ?? other, names.many ?? other, other];
}

// The compact patterns of one display width, by the magnitude of the value: how many zeros the
// value is divided by, and a template for each plural form -- one, many, other, and CLDR's
// explicit "1" (fr "mille" for exactly a thousand) -- in which {n} is the scaled number and the
// compact text is in brackets. An empty form falls back to other. Past the last row, the last row
// applies, as it does in ICU.
const MAX_MAGNITUDE = 24;

function displayed(parts) {
  let text = '';
  for (const p of parts) {
    if (p.type === 'integer') text += p.value;
    else if (p.type === 'fraction') text += '.' + p.value;
  }
  return text;
}

function compactTemplate(tag, parts) {
  let out = '';
  let inNumber = false;
  for (const p of parts) {
    if (['integer', 'group', 'decimal', 'fraction'].includes(p.type)) {
      if (!inNumber) out += '{n}';
      inNumber = true;
      continue;
    }
    inNumber = false;
    if (p.type === 'compact') {
      if (/[\[\]{}]/.test(p.value)) throw new Error(`bracket in compact text of ${tag}`);
      out += '[' + p.value + ']';
    } else if (p.type === 'literal') out += p.value;
    else throw new Error(`unexpected part ${p.type} in compact ${tag}`);
  }
  return out;
}

function compactTable(tag, compactDisplay) {
  const nf = new Intl.NumberFormat(tag, { notation: 'compact', compactDisplay });
  const plural = new Intl.PluralRules(tag);
  const rows = [];
  for (let m = 0; m <= MAX_MAGNITUDE; m++) {
    // Two at the magnitude shows how many digits stay in front of the point.
    const parts = nf.formatToParts(BigInt(2) * BigInt(10) ** BigInt(m));
    const integer = displayed(parts);
    const zeros = m - (integer.length - 1);
    const forms = { one: '', many: '', other: '', exact: '' };
    const scaledMagnitude = m - zeros;
    // Enough leads that every plural form a scaled number can take turns up: past a million
    // units of the last row, a short lead is a whole million (fr "many"), a long one is not.
    for (const lead of ['1', '1.5', '2', '1.1', '2.1', '3', '1.234567', '1.23456789012345']) {
      const [whole, fraction = ''] = lead.split('.');
      // The scaled value lead × 10^scaledMagnitude, then the zeros back on, as an exact BigInt-free string.
      const digits = whole + fraction;
      const exponent = scaledMagnitude + zeros - fraction.length;
      if (exponent < 0) continue;
      const value = digits + '0'.repeat(exponent);
      const shown = nf.formatToParts(value);
      const text = displayed(shown);
      const template = compactTemplate(tag, shown);
      // A pattern of its own for exactly one (fr "mille") has no digits in it at all.
      const scaled = text === '' ? 1 : Number(text);
      if (scaled === 1 && !forms.exact) forms.exact = template;
      const category = plural.select(scaled);
      if (text !== '' && category in forms && !forms[category]) forms[category] = template;
    }
    // A form no lead reached at this magnitude is the previous row's, when the divisor is the
    // same: fr "billion" for one past 10^18 billions, where the leads only reach "billions".
    const previous = rows[rows.length - 1];
    if (previous && previous[0] === zeros) {
      if (!forms.one) forms.one = previous[1];
      if (!forms.many) forms.many = previous[2];
    }
    if (!forms.other) throw new Error(`no other form for ${tag} ${compactDisplay} at ${m}`);
    for (const key of ['one', 'many', 'exact']) if (forms[key] === forms.other) forms[key] = '';
    if (forms.exact === forms.one) forms.exact = '';
    rows.push([zeros, forms.one, forms.many, forms.other, forms.exact]);
  }
  // The rows past the last change are the same as it.
  const same = (a, b) => a.every((x, i) => x === b[i]);
  while (rows.length > 1 && same(rows[rows.length - 1], rows[rows.length - 2])) rows.pop();
  return '&[' + rows.map(([zeros, ...forms]) => `(${zeros}, [${forms.map(rust).join(', ')}])`).join(', ') + ']';
}

function localeData(tag, name) {
  const sym = symbolCurrency(tag);
  const currencyOptions = { style: 'currency', currency: sym };
  const styles = [
    {},
    { style: 'percent' },
    currencyOptions,
    { ...currencyOptions, currencySign: 'accounting' },
    { style: 'currency', currency: 'USD', currencyDisplay: 'name' },
  ];
  const groups = styles.map((options) => `[${grouping(tag, options).join(', ')}]`);
  const symbols = [];
  const names = [];
  for (const code of CURRENCIES) {
    const symbol = part(tag, { style: 'currency', currency: code }, 1, 'currency');
    const narrow = part(tag, { style: 'currency', currency: code, currencyDisplay: 'narrowSymbol' }, 1, 'currency');
    if (symbol !== code || narrow !== code) symbols.push(`(${rust(code)}, ${rust(symbol)}, ${rust(narrow)})`);
    const [one, many, other] = pluralNames(tag, code);
    names.push(`(${rust(code)}, [${rust(one)}, ${rust(many)}, ${rust(other)}])`);
  }
  const t = (list) => `[${list.map(rust).join(', ')}]`;
  return `#[rustfmt::skip]
pub(super) static ${name}: NumberLocale = NumberLocale {
    decimal: ${rust(part(tag, {}, 1.5, 'decimal'))},
    group: ${rust(part(tag, { useGrouping: 'always' }, 1000, 'group'))},
    minus: ${rust(part(tag, {}, -1, 'minusSign'))},
    plus: ${rust(part(tag, { signDisplay: 'always' }, 1, 'plusSign'))},
    percent: ${rust(part(tag, { style: 'percent' }, 1, 'percentSign'))},
    nan: ${rust(part(tag, {}, NaN, 'nan'))},
    infinity: ${rust(part(tag, {}, Infinity, 'infinity'))},
    currency_decimal: ${rust(part(tag, currencyOptions, 1.5, 'decimal'))},
    currency_group: ${rust(part(tag, { ...currencyOptions, useGrouping: 'always' }, 1000, 'group'))},
    groups: [${groups.join(', ')}],
    min_grouping: ${minGrouping(tag)},
    plural: Plural::${pluralKind(tag)},
    ordinal: Ordinal::${ordinalKind(tag)},
    cardinal_categories: &${t(categories(tag, 'cardinal'))},
    ordinal_categories: &${t(categories(tag, 'ordinal'))},
    plural_ranges: ${pluralRanges(tag)},
    exponent: ${rust(part(tag, { notation: 'scientific' }, 12345, 'exponentSeparator'))},
    compact_short: ${compactTable(tag, 'short')},
    compact_long: ${compactTable(tag, 'long')},
    decimal_pattern: ${t(triple(tag, {}))},
    percent_pattern: ${t(triple(tag, { style: 'percent' }))},
    compact_percent_pattern: ${t(triple(tag, { style: 'percent', notation: 'compact' }))},
    currency_pattern: ${t(triple(tag, { style: 'currency', currency: sym }))},
    accounting_pattern: ${t(triple(tag, { style: 'currency', currency: sym, currencySign: 'accounting' }))},
    name_pattern: ${t(triple(tag, { style: 'currency', currency: 'USD', currencyDisplay: 'name' }))},
    symbols: &[${symbols.join(', ')}],
    names: &[${names.join(', ')}],
};
`;
}

function pluralKind(tag) {
  const language = tag.split('-')[0];
  switch (language) {
    case 'en':
    case 'de':
    case 'sv':
      return 'OneIntegerOne';
    case 'es':
      return 'OneSpanish';
    case 'fr':
      return 'OneFrench';
    case 'ja':
    case 'zh':
      return 'Other';
    default:
      throw new Error(`no plural rule for ${tag}`);
  }
}

function ordinalKind(tag) {
  const categories = new Intl.PluralRules(tag, { type: 'ordinal' }).resolvedOptions().pluralCategories.join(',');
  const language = tag.split('-')[0];
  if (language === 'en' && categories === 'one,two,few,other') return 'English';
  if (language === 'sv' && categories === 'one,other') return 'Swedish';
  if (language === 'fr' && categories === 'one,other') return 'French';
  if (categories === 'other') return 'Other';
  throw new Error(`no ordinal rule for ${tag}: ${categories}`);
}

function categories(tag, type) {
  return new Intl.PluralRules(tag, { type }).resolvedOptions().pluralCategories;
}

// What selectRange answers for a start and an end of each cardinal and ordinal form: CLDR's
// plural ranges, which ICU looks up by the two forms alone. Only the pairs whose answer is not
// "other" are kept; the renderer falls back to "other".
const SAMPLES = [0, 1, 2, 3, 4, 5, 11, 21, 22, 23, 1.5, 1000000];

function pluralRanges(tag) {
  const found = new Map();
  for (const type of ['cardinal', 'ordinal']) {
    const rules = new Intl.PluralRules(tag, { type });
    const sample = {};
    for (const value of SAMPLES) sample[rules.select(value)] ??= value;
    for (const category of categories(tag, type)) {
      if (sample[category] === undefined) throw new Error(`no sample for ${tag} ${type} ${category}`);
    }
    for (const [start, a] of Object.entries(sample)) {
      for (const [end, b] of Object.entries(sample)) {
        const result = rules.selectRange(a, b);
        const key = start + ' ' + end;
        if (found.has(key) && found.get(key) !== result) throw new Error(`range ${key} differs by type in ${tag}`);
        found.set(key, result);
      }
    }
  }
  const rows = [...found].filter(([, result]) => result !== 'other');
  return '&[' + rows.map(([key, result]) => `(${key.split(' ').map(rust).join(', ')}, ${rust(result)})`).join(', ') + ']';
}

function currencyDigits() {
  const rows = [];
  for (const code of Intl.supportedValuesOf('currency')) {
    const digits = new Intl.NumberFormat('en', { style: 'currency', currency: code }).resolvedOptions()
      .maximumFractionDigits;
    if (digits !== 2) rows.push(`(${rust(code)}, ${digits})`);
  }
  return rows;
}

let out = `${BEGIN}
// Read out of the ICU in Node ${process.versions.node} (CLDR ${process.versions.cldr}). Do not edit by hand; rustfmt leaves it alone so that a
// regenerated table diffs line by line.

/// The currencies whose minor unit is not two digits; every other code has two.
#[rustfmt::skip]
pub(super) static CURRENCY_DIGITS: &[(&str, u8)] = &[${currencyDigits().join(', ')}];

/// The currencies the symbol and name tables carry, in the order Intl.supportedValuesOf lists them.
#[rustfmt::skip]
pub(super) static KNOWN_CURRENCIES: &[&str] = &[${[...CURRENCIES].sort().map(rust).join(', ')}];

`;
for (const [tag, name] of LOCALES) out += localeData(tag, name) + '\n';
out += END;

const source = readFileSync(TARGET, 'utf8');
const start = source.indexOf(BEGIN);
const stop = source.indexOf(END);
if (start < 0 || stop < 0) throw new Error('markers not found in ' + TARGET);
writeFileSync(TARGET, source.slice(0, start) + out + source.slice(stop + END.length));
console.log('wrote', TARGET);
