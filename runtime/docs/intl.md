# Intl

`Intl` is a global with two formatters, `DateTimeFormat` and `NumberFormat`, the
`PluralRules` they choose words by, a `Segmenter`, plus `Intl.supportedValuesOf` and `Intl.getCanonicalLocales`. There is no ICU and no C behind it: the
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
| `__intl_resolve(fields)` | the hour cycle and the field widths of the pattern the fields pick, for `resolvedOptions` |
| `__intl_zone_names()` | the IANA zones the compiled tzdb knows |
| `__intl_number(value, options)` | one number, as parts |
| `__intl_plural(value, options)` | the plural form `PluralRules.prototype.select` answers |
| `__intl_plural_categories(locale, ordinal)` | the forms a rule can answer, for `resolvedOptions` |
| `__intl_plural_range(locale, start, end)` | the form of a range by the forms of its ends |
| `__intl_currency_digits(code)` | the minor unit of a currency |
| `__intl_currencies()` | the currencies the table names, for `supportedValuesOf('currency')` |
| `__intl_segment(granularity, string, start)` | the ends of the segments from one boundary on, one window's worth |
| `__intl_segment_containing(granularity, string, index)` | the segment holding one code unit |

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
locales in the table above.

The date data is not written by hand either. `scripts/gen-intl-dates.mjs` reads it out of Node's
ICU into `runtime/src/modules/intl/date_data.rs`: the month and weekday names, the day periods, the
GMT offset format, the hour cycles, the style patterns, and the pattern ICU's skeleton matching
picks for every combination of `weekday`, `year`, `month`, `day`, `hour`, `minute`, `second` and
`timeZoneName` (in every hour cycle). A formatter turns its options into a skeleton key
(`{ month: '2-digit', day: '2-digit' }` is `MMdd`) and looks the pattern up; sv-SE has `dd/MM`
there, en-US `MM/dd`. Before it writes the file the script renders every combination from the table
and compares it with Node's `formatToParts`, and the fields the pattern reports with Node's
`resolvedOptions`; one difference stops it. Run it again with a newer Node to move to a newer CLDR
(about a minute and a half).

Behaviour that follows V8 and ECMA-402:

- No date or time field means year, month and day, numeric (`2026-10-18` in sv-SE): no time.
  `toLocaleString` adds the time, `toLocaleDateString` only the date, `toLocaleTimeString` only the
  time, and only when no field on that side was named; `toLocaleDateString` with a `timeStyle`
  (or `toLocaleTimeString` with a `dateStyle`) is a TypeError.
- `hour12` wins over `hourCycle`, either over the locale's own cycle.
- `resolvedOptions` reports the widths of the pattern, not the ones asked for (a minute next to an
  hour is `2-digit`), read off the pattern the way V8 reads it, quirks included: es-ES
  `{ year, month: 'long' }` ("MMMM 'de' y") reports a `day`.
- `format` writes the U+202F before `AM`/`PM` as a plain space; `formatToParts` keeps U+202F.

Where it differs from Node: a zone's name (`timeZoneName: 'short'`, `'long'`, and the generic ones)
is the IANA identifier or its last segment rather than a localized name (UTC's short name, `UTC`,
happens to be right); the GMT offsets (`shortOffset`, `longOffset`) are localized. A locale outside the table falls back as
described above (fr-CA renders like fr-FR, not `2026-10-18`).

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

## Intl.Segmenter

`segment`, `resolvedOptions` and `supportedLocalesOf`, with the `grapheme`, `word` and `sentence`
granularities. `segment(string)` returns a Segments object that iterates `{ segment, index, input }`
(plus `isWordLike` for words) and has `containing(index)`. The boundaries are UAX #29's, from the
pure-Rust `unicode-segmentation` crate (`runtime/src/modules/intl/segment.rs`):

- Graphemes are extended grapheme clusters, the full rule set: emoji ZWJ sequences, flags, skin-tone
  modifiers, combining marks, Hangul syllables and jamo, CRLF, Indic conjuncts. They match Node.
- Words and sentences follow UAX #29's default rules. `isWordLike` is true when the segment holds a
  letter or a number (kana and ideographs included).
- Iteration is lazy: the prelude asks Rust for the segments of one window of the string at a time
  (2048 code units, growing when a segment is longer), so the first segment of a long string costs
  as much as the first of a short one. `containing(index)` walks windows from the start of the string.

Where it differs from Node: ICU, behind Node, splits Chinese and Japanese ideographs (and Thai, Lao,
Khmer, Burmese) into words with a dictionary or an LSTM model; that data is megabytes and is left
out. Here those scripts get UAX #29's default word rules: each Han ideograph is a word of its own
(`中文` is `中` and `文`, where Node gives `中文`), and Thai and the other complex-context scripts break
at every grapheme (`สวัสดีครับ` is seven words, where Node gives `สวัสดี` and `ครับ`). Kana runs, Hangul and
every space-separated script match Node. The locale is reported back by `resolvedOptions` but does
not change the rules, as it does not for ICU's root rules either.

## Not there yet

`Collator`, `ListFormat`, `RelativeTimeFormat`, `DisplayNames` and `Locale` are not
implemented; `Intl.Collator` and the others are `undefined`.
