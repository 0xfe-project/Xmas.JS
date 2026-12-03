# Intl

`Intl` is a global with two formatters, `DateTimeFormat` and `NumberFormat`, the
`PluralRules` they choose words by, plus `Intl.supportedValuesOf` and `Intl.getCanonicalLocales`. There is no ICU and no C behind it: the
CLDR data the two formatters need is a small table in Rust (`runtime/src/modules/intl/cldr_data.rs`),
and everything else is ordinary code.

## The seam

`js/intl.js` owns what ECMA-402 puts in JavaScript: the classes, reading the options in the order the
specification reads them, the locale negotiation, the defaults, `resolvedOptions`, and the patches
that make `Date.prototype.toLocale*String`, `Number.prototype.toLocaleString` and
`BigInt.prototype.toLocaleString` delegate. `modules/intl/` owns the rendering:

| function | what it does |
| --- | --- |
| `__intl_format(zone, epochMs, fields)` | one date, as text and parts |
| `__intl_zone_names()` | the IANA zones the compiled tzdb knows |
| `__intl_number(value, options)` | one number, as parts |
| `__intl_plural(value, options)` | the plural form `PluralRules.prototype.select` answers |
| `__intl_plural_categories(locale, ordinal)` | the forms a rule can answer, for `resolvedOptions` |
| `__intl_plural_range(locale, start, end)` | the form of a range by the forms of its ends |
| `__intl_currency_digits(code)` | the minor unit of a currency |
| `__intl_currencies()` | the currencies the table names, for `supportedValuesOf('currency')` |

## Locales

The table carries these locales, and a request resolves to one of them:

| request | resolves to (dates) | resolves to (numbers) |
| --- | --- | --- |
| `en`, `en-US`, any other `en-*` | en-US | en-US |
| `en-GB`, `en-AU`, `en-NZ`, `en-IE`, `en-ZA` | en-GB | en-GB |
| `en-IN` | en-GB | en-IN (3;2 grouping: `12,34,567`) |
| `de`, `de-DE`, other `de-*` | de | de-DE |
| `de-AT` | de | de-AT (a space groups a number, a point groups money) |
| `de-CH`, `de-LI` | de | de-CH (`'` groups, `.` is the decimal point) |
| `fr`, `fr-FR`, other `fr-*` | fr | fr-FR (U+202F groups) |
| `fr-CA` | fr | fr-CA |
| `fr-CH` | fr | fr-CH |
| `es`, `es-ES`, other `es-*` | es | es-ES (a four-digit number is not grouped) |
| `es-MX` | es | es-MX |
| `sv`, `sv-*` | sv | sv-SE (U+2212 is the minus sign) |
| `ja`, `ja-*` | ja | ja-JP |
| `zh`, `zh-CN`, other `zh-*` | zh | zh-CN |
| `zh-TW`, `zh-Hant-*` | zh | zh-TW |

Any other language falls back to en-US. `resolvedOptions().locale` reports the tag that was asked
for, not the one the table resolved it to; Node would report the best match it has, which is a
different answer for a language this table does not carry.

The number data -- separators, group sizes, the affix pattern for every style and sign, currency
symbols and names, the compact patterns for every magnitude and plural form, the plural categories
and plural ranges -- is not written by hand. `scripts/gen-intl-numbers.mjs` reads it out of the
Intl of the Node that runs it (ICU, so CLDR) and rewrites the generated section of
`cldr_data.rs`. Run it again with a newer Node to move to a newer CLDR.

## Intl.NumberFormat

What it does:

- `style`: `decimal`, `percent`, `currency`.
- `currency` with `currencyDisplay` `symbol`, `narrowSymbol`, `code` and `name`, and `currencySign`
  `standard` and `accounting`. The symbols and names cover 30 currencies (USD, EUR, JPY, GBP, CNY,
  INR, CHF, CAD, AUD, NZD, HKD, TWD, KRW, SGD, SEK, NOK, DKK, PLN, CZK, HUF, RUB, BRL, MXN, ZAR, TRY,
  ILS, THB, IDR, KWD, BHD). Any other well-formed code still formats, with the code itself as its
  symbol and its name. The number of fraction digits is CLDR's for every currency ICU knows (JPY 0,
  KWD and BHD 3, and so on).
- `minimumIntegerDigits`, `minimumFractionDigits`, `maximumFractionDigits`,
  `minimumSignificantDigits`, `maximumSignificantDigits`, `roundingPriority`, `roundingIncrement`,
  `trailingZeroDisplay`.
- `roundingMode`: all nine (`ceil`, `floor`, `expand`, `trunc`, `halfCeil`, `halfFloor`,
  `halfExpand`, `halfTrunc`, `halfEven`).
- `useGrouping`: `true`/`'always'`, `false`, `'auto'`, `'min2'`; `'auto'` follows the locale's
  minimum grouping digits.
- `signDisplay`: `auto`, `never`, `always`, `exceptZero`, `negative`.
- `notation`: `standard`, `compact` (with `compactDisplay` `short` and `long`), `scientific` and
  `engineering`. See below.
- `format` (a getter returning a function bound to the formatter), `formatToParts`,
  `resolvedOptions`, `NumberFormat.supportedLocalesOf`. The constructor may be called without
  `new`.
- `Number.prototype.toLocaleString` and `BigInt.prototype.toLocaleString` are
  `new Intl.NumberFormat(locales, options).format(this)`.

### Rounding is decimal

A value is never rounded as a binary float. A Number is turned into the shortest decimal text that
reads back as the same double -- which is what V8 rounds as well -- and ToRawFixed and
ToRawPrecision run on those digits. So `new Intl.NumberFormat('en', { maximumFractionDigits: 2 })`
formats `1.005` as `1.01`, the same as Node, where `(1.005).toFixed(2)` is `"1.00"`. A BigInt and a
numeric string (`format('1.0005')`) are formatted from their exact digits, so a 30-digit BigInt keeps
all thirty. A numeric string past the range of a double is infinity, as in V8.

NaN, ±Infinity and -0 follow the specification: `-0` formats as `-0` under `signDisplay: 'auto'`,
and a negative value that rounds to zero keeps its sign the same way (`-0.001` to two places is
`-0`).

### Compact, scientific and engineering notation

`notation: 'compact'` renders `12K`, `12 thousand`, `1.2M`, `1.2万`; de-DE's short form leaves a
number under a million alone (`12.345`), as CLDR does. The patterns are CLDR's, read out of Node
for each magnitude up to 10^24 and each plural form of the scaled number (fr `mille` for exactly a
thousand, `1,1 millier`, `2 millions`); past the last one the last one applies, so `1e21` is
`1,000,000,000T`, as in ICU. With no digit options, compact rounds to two significant digits or to
a whole number, whichever keeps more (`1.2K`, `12K`, `123K`), and a value that rounds up into the
next magnitude is scaled again (`999950` is `1M`, not `1000K`). Its default `useGrouping` is
`min2`. A compact currency is always short (there is no long compact currency in CLDR), and a
compact percent takes its sign from the unit pattern, as ICU does: `12 %` with a plain space, a
part of type `unit`. A currency name after a compact number takes the plural of the whole value
(`1,2 k euros`).

`scientific` and `engineering` write the mantissa with the locale's exponent separator (`E`, sv
`×10^`) and the exponent as `exponentSeparator`, `exponentMinusSign` and `exponentInteger` parts;
the mantissa is never grouped.

### Not supported

These throw rather than render something wrong:

| option | error |
| --- | --- |
| `style: 'unit'` | RangeError (a TypeError when `unit` is missing, as the specification asks) |

Also missing, without an error because there is nothing to call:

- `formatRange` and `formatRangeToParts`.
- Numbering systems other than `latn`. The `numberingSystem` option and a `-u-nu-` extension are
  accepted and ignored; `resolvedOptions().numberingSystem` is always `latn`.
- `unitDisplay` is read and validated, and has nothing to apply to.

### Where it differs from Node

The parts are the same as Node 24's for every locale and currency in the table; the tests in
`runtime/tests/intl.rs` assert Node's own output. Where they part:

- `resolvedOptions()` follows the specification. V8 reads its answer back from ICU, and so reports
  `currencySign: 'standard'` when `signDisplay` is `'never'`, and `roundingPriority: 'auto'` for
  some combinations with `trailingZeroDisplay: 'stripIfInteger'`. This runtime reports what was
  asked for.
- `{ roundingIncrement: 5 }` alone resolves to zero fraction digits, as the specification says; V8
  throws a RangeError.
- ICU rounds to a `roundingIncrement` through a double, so V8 gets digits wrong past 2^53 there
  (`1e300` comes out with a stray `4` in the middle). This runtime does not.
- A currency outside the 30 above shows its code where ICU may have a symbol (`XAF` rather than
  `FCFA`).
- A locale outside the table falls back as described above.

## Intl.DateTimeFormat

`format`, `formatToParts`, `formatRange`, `formatRangeToParts`, `resolvedOptions` and
`supportedLocalesOf`, over the gregorian calendar and the compiled tzdb. Dates render with the
locales in the table above; the CLDR patterns cover the four date and time styles and the
numeric, short and long fields.

## Intl.PluralRules

`select`, `selectRange`, `resolvedOptions` and `supportedLocalesOf`, with `type` `cardinal` and
`ordinal` and every digit option of NumberFormat; the number is rounded by them before its form is
chosen (`{ minimumFractionDigits: 1 }` makes `1` "other" in English). The rules are CLDR's for the
languages of the table: en (cardinal one/other; ordinal one/two/few/other), de, es and fr (fr and es
have "many" for whole millions, fr's ordinal "one" is 1), sv (ordinal "one" for 1 and 2), ja and zh
(one form). The categories and the plural ranges are read out of Node with the rest of the number
data; the rules themselves are written in `modules/intl/number.rs`.

`resolvedOptions().locale` is the language alone (`en-US` resolves to `en`), as in V8, since the
rules are a language's; a language outside the table resolves to the default locale and uses the
English rules, where Node would have rules of its own for it.

## Not there yet

`Collator`, `ListFormat`, `RelativeTimeFormat`, `DisplayNames`, `Segmenter` and `Locale` are not
implemented; `Intl.Collator` and the others are `undefined`.
