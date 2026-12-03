//! The CLDR facts a date format needs, for a handful of locales.
//!
//! This is not ICU. The data is ICU's answer to every question a DateTimeFormat can ask, read out
//! of Node by scripts/gen-intl-dates.mjs into date_data.rs: the month and weekday names, the day
//! periods, the hour cycles, the style patterns, and the pattern ICU's skeleton matching picks for
//! every combination of fields an options bag can name. Nothing here assembles a pattern out of
//! pieces; a bag of fields becomes a skeleton key and the key is looked up. A locale that is not in
//! the table falls back to the one whose language matches, then to en-US.
//!
//! The patterns are CLDR patterns (UTS #35): y year, M/L month, d day, E/c weekday, H hour 0-23,
//! h hour 1-12, K hour 0-11, k hour 1-24, m minute, s second, a day period, z/O/v time zone, and
//! 'quoted literal text'.

use temporal_rs::ZonedDateTime;

use super::Fields;
use super::date_data;

/// One locale's date data, as scripts/gen-intl-dates.mjs writes it.
pub(super) struct DateLocale {
    /// Wide, abbreviated and narrow, as a date writes them (M); then the same standing alone (L).
    pub months: [[&'static str; 12]; 6],
    /// Wide, abbreviated and narrow, Sunday first, in a date (E); then standing alone (c).
    pub days: [[&'static str; 7]; 6],
    /// The GMT offset format: "GMT" (or fr's "UTC") and the minus sign after it.
    pub gmt: &'static str,
    pub minus: &'static str,
    pub am: &'static str,
    pub pm: &'static str,
    /// The cycle with no option, with hour12: true, and with hour12: false.
    pub hour_cycle: &'static str,
    pub hour_cycle_12: &'static str,
    pub hour_cycle_24: &'static str,
    /// full, long, medium, short.
    pub date_styles: [&'static str; 4],
    /// Per hour cycle (h23, h12, h11, h24), per style.
    pub time_styles: [[&'static str; 4]; 4],
    /// Per hour cycle, per date style, per time style.
    pub style_pairs: [[[&'static str; 4]; 4]; 4],
    /// How a date and a time are joined, by how wordy the date is: a long month and a long weekday,
    /// a long month, a short month, anything else. {1} is the date, {0} the time.
    pub joins: [&'static str; 4],
    /// Skeleton key to pattern, sorted by key.
    pub dates: &'static [(&'static str, &'static str)],
    pub times: &'static [(&'static str, &'static str)],
    pub mixed: &'static [(&'static str, &'static str)],
}

/// The order the style tables keep the hour cycles in.
const CYCLES: [&str; 4] = ["h23", "h12", "h11", "h24"];

fn style_index(style: &str) -> usize {
    match style {
        "full" => 0,
        "long" => 1,
        "medium" => 2,
        _ => 3,
    }
}

/// The locale a tag resolves to: the language and region when the table has them, the language
/// alone when it only has that, en-US otherwise.
pub(super) fn lookup(tag: &str) -> &'static DateLocale {
    let lower = tag.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split(['-', '_']).collect();
    let language = parts.first().copied().unwrap_or("en");
    let region = parts.get(1).copied().unwrap_or("");
    match language {
        "en" => match region {
            "gb" | "au" | "nz" | "ie" | "za" | "in" => &date_data::EN_GB,
            _ => &date_data::EN_US,
        },
        "sv" => &date_data::SV,
        "de" => &date_data::DE,
        "fr" => &date_data::FR,
        "es" => &date_data::ES,
        "ja" => &date_data::JA,
        "zh" => &date_data::ZH,
        _ => &date_data::EN_US,
    }
}

fn find(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|(entry, _)| (*entry).cmp(key))
        .ok()
        .map(|at| table[at].1)
}

/// The hour cycle the options resolve to: hour12 wins over hourCycle, and either over the
/// locale's own.
fn hour_cycle(locale: &'static DateLocale, fields: &Fields) -> &'static str {
    match fields.hour12 {
        Some(true) => locale.hour_cycle_12,
        Some(false) => locale.hour_cycle_24,
        None => match fields.hour_cycle.as_deref() {
            Some(cycle) => CYCLES
                .iter()
                .copied()
                .find(|known| *known == cycle)
                .unwrap_or(locale.hour_cycle),
            None => locale.hour_cycle,
        },
    }
}

fn hour_letter(cycle: &str) -> char {
    match cycle {
        "h11" => 'K',
        "h12" => 'h',
        "h24" => 'k',
        _ => 'H',
    }
}

/// h11 and h24 are kept as the h12 and h23 patterns, unless they differ.
fn base_letter(letter: char) -> char {
    match letter {
        'K' => 'h',
        'k' => 'H',
        other => other,
    }
}

/// The hour letters of a pattern, outside its quoted text, made `letter`.
fn swap_hour(pattern: &str, letter: char) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut quoted = false;
    for character in pattern.chars() {
        if character == '\'' {
            quoted = !quoted;
        }
        if !quoted && matches!(character, 'h' | 'H' | 'k' | 'K') {
            out.push(letter);
        } else {
            out.push(character);
        }
    }
    out
}

fn two(value: Option<&str>, letter: char, out: &mut String) {
    match value {
        Some("2-digit") => {
            out.push(letter);
            out.push(letter);
        }
        Some(_) => out.push(letter),
        None => {}
    }
}

/// The skeleton keys a bag of fields asks for, the way date_data.rs spells them.
fn keys(fields: &Fields, letter: char) -> (String, String) {
    let mut date = String::new();
    date.push_str(match fields.weekday.as_deref() {
        Some("long") => "EEEE",
        Some("narrow") => "EEEEE",
        Some(_) => "E",
        None => "",
    });
    two(fields.year.as_deref(), 'y', &mut date);
    date.push_str(match fields.month.as_deref() {
        Some("numeric") => "M",
        Some("2-digit") => "MM",
        Some("short") => "MMM",
        Some("long") => "MMMM",
        Some("narrow") => "MMMMM",
        _ => "",
    });
    two(fields.day.as_deref(), 'd', &mut date);
    let mut time = String::new();
    two(fields.hour.as_deref(), letter, &mut time);
    two(fields.minute.as_deref(), 'm', &mut time);
    two(fields.second.as_deref(), 's', &mut time);
    let zone = fields.time_zone_name.as_deref().map(zone_letters);
    // A bag with no field at all is the default date: year, month and day, numeric.
    if date.is_empty() && time.is_empty() {
        date.push_str("yMd");
    }
    if let Some(zone) = zone {
        time.push_str(zone);
    }
    (date, time)
}

fn zone_letters(style: &str) -> &'static str {
    match style {
        "long" => "zzzz",
        "shortOffset" => "O",
        "longOffset" => "OOOO",
        "shortGeneric" => "v",
        "longGeneric" => "vvvv",
        _ => "z",
    }
}

fn level(date: &str) -> usize {
    let width = |letter: char| date.chars().filter(|c| *c == letter).count();
    match (width('M'), width('E')) {
        (4, 4) => 0,
        (4, _) => 1,
        (3, _) => 2,
        _ => 3,
    }
}

fn time_pattern(locale: &'static DateLocale, key: &str, letter: char) -> String {
    if let Some(pattern) = find(locale.times, key) {
        return pattern.to_string();
    }
    let base: String = key.chars().map(base_letter).collect();
    swap_hour(find(locale.times, &base).unwrap_or(""), letter)
}

/// What a resolved formatter knows before it formats anything: its pattern and its hour cycle
/// (None when the pattern has no hour).
pub(super) struct Resolved {
    pub pattern: String,
    pub hour_cycle: Option<&'static str>,
}

/// The pattern a set of options asks for.
pub(super) fn resolve(fields: &Fields) -> Resolved {
    let locale = lookup(&fields.locale);
    let cycle = hour_cycle(locale, fields);
    let letter = hour_letter(cycle);
    let at = CYCLES.iter().position(|known| *known == cycle).unwrap_or(0);
    let date_style = fields.date_style.as_deref().map(style_index);
    let time_style = fields.time_style.as_deref().map(style_index);
    let pattern = match (date_style, time_style) {
        (Some(date), None) => locale.date_styles[date].to_string(),
        (None, Some(time)) => locale.time_styles[at][time].to_string(),
        (Some(date), Some(time)) => locale.style_pairs[at][date][time].to_string(),
        (None, None) => {
            let (date, time) = keys(fields, letter);
            if time.is_empty() {
                find(locale.dates, &date).unwrap_or("").to_string()
            } else if date.is_empty() {
                time_pattern(locale, &time, letter)
            } else {
                let base: String = time.chars().map(base_letter).collect();
                let whole = date.clone() + &time;
                if let Some(pattern) = find(locale.mixed, &whole) {
                    pattern.to_string()
                } else if let Some(pattern) = find(locale.mixed, &(date.clone() + &base)) {
                    swap_hour(pattern, letter)
                } else {
                    locale.joins[level(&date)]
                        .replace("{1}", find(locale.dates, &date).unwrap_or(""))
                        .replace("{0}", &time_pattern(locale, &time, letter))
                }
            }
        }
    };
    let has_hour = pattern_letters(&pattern).any(|(c, _)| matches!(c, 'h' | 'H' | 'k' | 'K'));
    Resolved {
        pattern,
        hour_cycle: has_hour.then_some(cycle),
    }
}

/// The letter groups of a pattern, outside its quoted text: the letter and how many times it
/// repeats.
fn pattern_letters(pattern: &str) -> impl Iterator<Item = (char, usize)> + '_ {
    let mut chars = pattern.chars().peekable();
    let mut quoted = false;
    std::iter::from_fn(move || {
        while let Some(character) = chars.next() {
            if character == '\'' {
                quoted = !quoted;
                continue;
            }
            if quoted || !character.is_ascii_alphabetic() {
                continue;
            }
            return Some((character, 1 + consume(&mut chars, character)));
        }
        None
    })
}

/// The options V8 reports for a pattern, in the order it reports them, each with the letters it
/// looks for, longest first.
const REPORTED: &[(&str, &[(&str, &str)])] = &[
    (
        "weekday",
        &[
            ("EEEEE", "narrow"),
            ("EEEE", "long"),
            ("EEE", "short"),
            ("ccccc", "narrow"),
            ("cccc", "long"),
            ("ccc", "short"),
        ],
    ),
    (
        "era",
        &[("GGGGG", "narrow"), ("GGGG", "long"), ("GGG", "short")],
    ),
    ("year", &[("yy", "2-digit"), ("y", "numeric")]),
    (
        "month",
        &[
            ("MMMMM", "narrow"),
            ("MMMM", "long"),
            ("MMM", "short"),
            ("MM", "2-digit"),
            ("M", "numeric"),
            ("LLLLL", "narrow"),
            ("LLLL", "long"),
            ("LLL", "short"),
            ("LL", "2-digit"),
            ("L", "numeric"),
        ],
    ),
    ("day", &[("dd", "2-digit"), ("d", "numeric")]),
    (
        "dayPeriod",
        &[
            ("BBBBB", "narrow"),
            ("bbbbb", "narrow"),
            ("BBBB", "long"),
            ("bbbb", "long"),
            ("B", "short"),
            ("b", "short"),
        ],
    ),
    (
        "hour",
        &[
            ("HH", "2-digit"),
            ("H", "numeric"),
            ("hh", "2-digit"),
            ("h", "numeric"),
            ("kk", "2-digit"),
            ("k", "numeric"),
            ("KK", "2-digit"),
            ("K", "numeric"),
        ],
    ),
    ("minute", &[("mm", "2-digit"), ("m", "numeric")]),
    ("second", &[("ss", "2-digit"), ("s", "numeric")]),
    (
        "fractionalSecondDigits",
        &[("SSS", "3"), ("SS", "2"), ("S", "1")],
    ),
    (
        "timeZoneName",
        &[
            ("zzzz", "long"),
            ("z", "short"),
            ("OOOO", "longOffset"),
            ("O", "shortOffset"),
            ("vvvv", "longGeneric"),
            ("v", "shortGeneric"),
        ],
    ),
];

/// The options resolvedOptions reports for a pattern, and their widths.
///
/// This is what V8 does, quirks and all: it looks for each option's letter groups, longest first,
/// anywhere in the pattern, quoted text included. So es-ES "MMMM 'de' y" reports a day, en-US
/// "E' (month: 'LL')'" an hour and a minute, and de-DE "E' (Monat: 'LLLL')'" a numeric month
/// (the "M" of "Monat").
/// A fractionalSecondDigits value is a number; every other value is a string. The table spells a short weekday "E"; ICU's
/// pattern, which V8 reads, has "EEE", so the search runs over the pattern with that put back.
pub(super) fn resolved_fields(pattern: &str) -> Vec<(&'static str, &'static str)> {
    let mut view = String::with_capacity(pattern.len() + 4);
    let mut chars = pattern.chars().peekable();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        if character == '\'' {
            quoted = !quoted;
            continue;
        }
        let width = 1 + consume(&mut chars, character);
        let width = if !quoted && matches!(character, 'E' | 'c') {
            width.max(3)
        } else {
            width
        };
        for _ in 0..width {
            view.push(character);
        }
    }
    REPORTED
        .iter()
        .filter_map(|(name, pairs)| {
            pairs
                .iter()
                .find(|(letters, _)| view.contains(letters))
                .map(|(_, value)| (*name, *value))
        })
        .collect()
}

/// One piece of a formatted value: a field and what it rendered as, or literal text between.
pub(super) struct Part {
    pub kind: &'static str,
    pub value: String,
}

/// Format an instant in a zone, as the whole text and as the parts it is made of.
///
/// The text is the parts joined, with every U+202F (the narrow no-break space CLDR puts before
/// "AM" and "PM") made a plain space: V8 does that in format() and not in formatToParts().
pub(super) fn render_parts(zoned: &ZonedDateTime, fields: &Fields) -> (String, Vec<Part>) {
    let table = lookup(&fields.locale);
    let resolved = resolve(fields);
    let mut parts = Vec::with_capacity(16);
    let text = format_pattern(zoned, &resolved.pattern, table, &mut parts);
    (text.replace('\u{202f}', " "), parts)
}

/// A literal is merged with the literal before it: a caller reading parts wants the punctuation
/// between two fields as one piece, not as one piece per character.
fn push_literal(parts: &mut Vec<Part>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = parts.last_mut()
        && last.kind == "literal"
    {
        last.value.push_str(text);
        return;
    }
    parts.push(Part {
        kind: "literal",
        value: text.to_string(),
    });
}

fn format_pattern(
    zoned: &ZonedDateTime,
    pattern: &str,
    locale: &'static DateLocale,
    parts: &mut Vec<Part>,
) -> String {
    let mut out = String::with_capacity(pattern.len() * 2);
    let mut literal = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\'' => {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    literal.push('\'');
                } else {
                    for quoted in chars.by_ref() {
                        if quoted == '\'' {
                            break;
                        }
                        literal.push(quoted);
                    }
                }
            }
            'y' | 'Y' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = year(zoned.year() as i64, width);
                field(&mut out, parts, &mut literal, "year", rendered);
            }
            'M' | 'L' => {
                let width = 1 + consume(&mut chars, character);
                let standalone = if character == 'L' { 3 } else { 0 };
                let rendered = month(zoned.month() as i64, width, standalone, locale);
                field(&mut out, parts, &mut literal, "month", rendered);
            }
            'd' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = pad(zoned.day() as i64, width);
                field(&mut out, parts, &mut literal, "day", rendered);
            }
            'E' | 'e' | 'c' => {
                let width = 1 + consume(&mut chars, character);
                // day_of_week counts Monday as 1; the tables are Sunday-first.
                let index = (zoned.day_of_week() % 7) as usize;
                let standalone = if character == 'c' { 3 } else { 0 };
                let length = match width {
                    4 => 0,
                    5 => 2,
                    _ => 1,
                };
                let rendered = locale.days[standalone + length][index].to_string();
                field(&mut out, parts, &mut literal, "weekday", rendered);
            }
            'a' | 'b' | 'B' => {
                consume(&mut chars, character);
                let rendered = if zoned.hour() < 12 {
                    locale.am
                } else {
                    locale.pm
                };
                field(
                    &mut out,
                    parts,
                    &mut literal,
                    "dayPeriod",
                    rendered.to_string(),
                );
            }
            'h' | 'H' | 'K' | 'k' => {
                let width = 1 + consume(&mut chars, character);
                let hour = zoned.hour() as i64;
                let value = match character {
                    'h' => {
                        if hour % 12 == 0 {
                            12
                        } else {
                            hour % 12
                        }
                    }
                    'H' => hour,
                    'K' => hour % 12,
                    _ => {
                        if hour == 0 {
                            24
                        } else {
                            hour
                        }
                    }
                };
                field(&mut out, parts, &mut literal, "hour", pad(value, width));
            }
            'm' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = pad(zoned.minute() as i64, width);
                field(&mut out, parts, &mut literal, "minute", rendered);
            }
            's' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = pad(zoned.second() as i64, width);
                field(&mut out, parts, &mut literal, "second", rendered);
            }
            'S' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = pad(zoned.millisecond() as i64, width.min(3));
                field(&mut out, parts, &mut literal, "fractionalSecond", rendered);
            }
            'z' | 'v' | 'V' | 'O' | 'Z' | 'X' | 'x' => {
                let width = 1 + consume(&mut chars, character);
                let rendered = zone(zoned, width, character, locale);
                field(&mut out, parts, &mut literal, "timeZoneName", rendered);
            }
            other => literal.push(other),
        }
    }
    if !literal.is_empty() {
        out.push_str(&literal);
        push_literal(parts, &literal);
    }
    out
}

/// Push one rendered field, flushing the literal text that came before it.
fn field(
    out: &mut String,
    parts: &mut Vec<Part>,
    literal: &mut String,
    kind: &'static str,
    value: String,
) {
    if !literal.is_empty() {
        out.push_str(literal);
        push_literal(parts, literal);
        literal.clear();
    }
    out.push_str(&value);
    parts.push(Part { kind, value });
}

fn consume(chars: &mut std::iter::Peekable<std::str::Chars>, character: char) -> usize {
    let mut extra = 0;
    while chars.peek() == Some(&character) {
        chars.next();
        extra += 1;
    }
    extra
}

fn year(year: i64, width: usize) -> String {
    if width == 2 {
        format!("{:02}", year.rem_euclid(100))
    } else {
        format!("{year}")
    }
}

fn month(month: i64, width: usize, standalone: usize, locale: &'static DateLocale) -> String {
    let index = (month - 1).clamp(0, 11) as usize;
    match width {
        1 => format!("{month}"),
        2 => format!("{month:02}"),
        3 => locale.months[standalone + 1][index].to_string(),
        5 => locale.months[standalone + 2][index].to_string(),
        _ => locale.months[standalone][index].to_string(),
    }
}

fn pad(value: i64, width: usize) -> String {
    if width >= 2 {
        format!("{value:02}")
    } else {
        format!("{value}")
    }
}

/// A zone as the pattern letter renders it: a name for 'z', a GMT offset for 'O', an ISO offset
/// for 'X'. The CLDR long zone names need a locale's zone display names, which this table does
/// not carry, so those fall back to the identifier.
fn zone(zoned: &ZonedDateTime, width: usize, letter: char, locale: &'static DateLocale) -> String {
    let name = zoned
        .time_zone()
        .identifier()
        .unwrap_or_else(|_| "UTC".to_string());
    if letter == 'X' || letter == 'x' {
        let text = zoned.offset().to_string();
        if text == "+00:00" && letter == 'X' {
            return "Z".to_string();
        }
        if width == 1 {
            return text.trim_end_matches(":00").to_string();
        }
        return text;
    }
    if letter == 'O' {
        // "GMT+8" and "GMT+5:30" short, "GMT+08:00" long, in the locale's GMT format.
        let text = zoned.offset().to_string();
        let sign = if text.starts_with('-') {
            locale.minus
        } else {
            "+"
        };
        let gmt = locale.gmt;
        let minutes = &text[4..6];
        if width >= 4 {
            return format!("{gmt}{sign}{}:{minutes}", &text[1..3]);
        }
        let hours = text[1..3].trim_start_matches('0');
        let hours = if hours.is_empty() { "0" } else { hours };
        if minutes == "00" {
            return format!("{gmt}{sign}{hours}");
        }
        return format!("{gmt}{sign}{hours}:{minutes}");
    }
    let name = name.as_str();
    if width >= 4 {
        name.to_string()
    } else {
        name.rsplit('/').next().unwrap_or(name).replace('_', " ")
    }
}

// --- numbers ------------------------------------------------------------------------------------
//
// The CLDR facts a NumberFormat needs: the symbols, the grouping sizes, the affix patterns for
// each style and sign, and the currency symbols and names. The values below the marker are read
// out of Node's ICU by scripts/gen-intl-numbers.mjs; the lookup and the types are written here.

/// The cardinal plural rule of a locale, read off the digits as they were rendered: it picks a
/// currency name, a compact pattern, and what PluralRules answers.
#[derive(Clone, Copy)]
pub(super) enum Plural {
    /// en, de, sv: "one" is an integer 1 with no visible fraction digits.
    OneIntegerOne,
    /// es: "one" is the value 1, whatever its fraction digits; "many" is a whole million.
    OneSpanish,
    /// fr: "one" is an integer part of 0 or 1; "many" is a whole million.
    OneFrench,
    /// ja, zh: one form for every number.
    Other,
}

/// The ordinal plural rule of a locale (1st, 2nd, 3rd), for PluralRules with type "ordinal".
#[derive(Clone, Copy)]
pub(super) enum Ordinal {
    /// en: one ends in 1, two in 2, few in 3, except 11, 12 and 13.
    English,
    /// sv: one ends in 1 or 2, except 11 and 12.
    Swedish,
    /// fr: one is exactly 1.
    French,
    /// de, es, ja, zh: one form for every number.
    Other,
}

/// A compact notation table: for each magnitude of a value (the row index; past the last row,
/// the last row), how many zeros the value is divided by, and a template for each plural form
/// of the scaled number -- one, many, other, and CLDR's explicit "1" -- in which {n} is the
/// number and the compact text is in brackets. An empty template falls back to other.
pub(super) type CompactTable = &'static [(u8, [&'static str; 4])];

/// The number data for one locale. A pattern is three templates -- for a positive value, for a
/// negative one, and for a positive one with an explicit plus sign -- in which {n} is the number,
/// {-} and {+} the signs, {%} the percent sign ({u} as a unit), {c} the currency, and the rest
/// literal text.
pub(super) struct NumberLocale {
    pub decimal: &'static str,
    pub group: &'static str,
    pub minus: &'static str,
    pub plus: &'static str,
    pub percent: &'static str,
    pub nan: &'static str,
    pub infinity: &'static str,
    /// The separators a currency is written with, where they differ from a plain number's:
    /// de-AT groups a number with a space and an amount of money with a point.
    pub currency_decimal: &'static str,
    pub currency_group: &'static str,
    /// For the decimal, percent, currency, accounting and currency-name patterns in that order:
    /// the size of the group next to the decimal separator, and of every group above it.
    pub groups: [[u8; 2]; 5],
    /// How many digits must stand in front of the first separator for "auto" grouping to apply.
    pub min_grouping: u8,
    pub plural: Plural,
    pub ordinal: Ordinal,
    /// The plural forms each rule can answer, in the order resolvedOptions() lists them.
    pub cardinal_categories: &'static [&'static str],
    pub ordinal_categories: &'static [&'static str],
    /// The form of a range by the forms of its two ends, where that is not "other".
    pub plural_ranges: &'static [(&'static str, &'static str, &'static str)],
    /// The text between the mantissa and the exponent in scientific notation.
    pub exponent: &'static str,
    pub compact_short: CompactTable,
    pub compact_long: CompactTable,
    pub decimal_pattern: [&'static str; 3],
    pub percent_pattern: [&'static str; 3],
    /// The percent pattern in compact notation, which ICU takes from the unit "percent".
    pub compact_percent_pattern: [&'static str; 3],
    pub currency_pattern: [&'static str; 3],
    pub accounting_pattern: [&'static str; 3],
    pub name_pattern: [&'static str; 3],
    /// Code, symbol, narrow symbol: only the currencies whose symbol is not the code.
    pub symbols: &'static [(&'static str, &'static str, &'static str)],
    /// Code, then the name for the plural forms one, many and other.
    pub names: &'static [(&'static str, [&'static str; 3])],
}

/// The number locale a tag resolves to, by the same rule as the date table: the language and the
/// region when the table carries the pair, the language alone otherwise, en-US for a language it
/// does not carry.
pub(super) fn lookup_number(tag: &str) -> &'static NumberLocale {
    let lower = tag.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split(['-', '_']).collect();
    let language = parts.first().copied().unwrap_or("en");
    let has = |code: &str| parts.iter().skip(1).any(|part| *part == code);
    match language {
        "en" if has("in") => &NUM_EN_IN,
        "en" if ["gb", "au", "nz", "ie", "za"]
            .iter()
            .any(|region| has(region)) =>
        {
            &NUM_EN_GB
        }
        "en" => &NUM_EN_US,
        "de" if has("ch") || has("li") => &NUM_DE_CH,
        "de" if has("at") => &NUM_DE_AT,
        "de" => &NUM_DE,
        "fr" if has("ca") => &NUM_FR_CA,
        "fr" if has("ch") => &NUM_FR_CH,
        "fr" => &NUM_FR,
        "es" if has("mx") => &NUM_ES_MX,
        "es" => &NUM_ES,
        "sv" => &NUM_SV,
        "ja" => &NUM_JA,
        "zh" if has("tw") || has("hant") => &NUM_ZH_TW,
        "zh" => &NUM_ZH,
        _ => &NUM_EN_US,
    }
}

/// The number of fraction digits a currency is written with.
pub(super) fn currency_digits(code: &str) -> u8 {
    CURRENCY_DIGITS
        .iter()
        .find(|(name, _)| *name == code)
        .map(|(_, digits)| *digits)
        .unwrap_or(2)
}

// --- BEGIN GENERATED NUMBER DATA (scripts/gen-intl-numbers.mjs) ---
// Read out of the ICU in Node 24.20.0 (CLDR 48.0). Do not edit by hand; rustfmt leaves it alone so that a
// regenerated table diffs line by line.

/// The currencies whose minor unit is not two digits; every other code has two.
#[rustfmt::skip]
pub(super) static CURRENCY_DIGITS: &[(&str, u8)] = &[("AFN", 0), ("ALL", 0), ("BHD", 3), ("BIF", 0), ("CLP", 0), ("COP", 0), ("DJF", 0), ("GNF", 0), ("HUF", 0), ("IDR", 0), ("IQD", 0), ("IRR", 0), ("ISK", 0), ("JOD", 3), ("JPY", 0), ("KMF", 0), ("KPW", 0), ("KRW", 0), ("KWD", 3), ("LAK", 0), ("LBP", 0), ("LYD", 3), ("MGA", 0), ("MMK", 0), ("OMR", 3), ("PKR", 0), ("PYG", 0), ("RWF", 0), ("SLL", 0), ("SOS", 0), ("SYP", 0), ("TND", 3), ("UGX", 0), ("VND", 0), ("VUV", 0), ("XAF", 0), ("XOF", 0), ("XPF", 0), ("YER", 0)];

/// The currencies the symbol and name tables carry, in the order Intl.supportedValuesOf lists them.
#[rustfmt::skip]
pub(super) static KNOWN_CURRENCIES: &[&str] = &["AUD", "BHD", "BRL", "CAD", "CHF", "CNY", "CZK", "DKK", "EUR", "GBP", "HKD", "HUF", "IDR", "ILS", "INR", "JPY", "KRW", "KWD", "MXN", "NOK", "NZD", "PLN", "RUB", "SEK", "SGD", "THB", "TRY", "TWD", "USD", "ZAR"];

#[rustfmt::skip]
pub(super) static NUM_EN_US: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::English,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["one", "two", "few", "other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}[K]", ""]), (3, ["", "", "{n}[K]", ""]), (3, ["", "", "{n}[K]", ""]), (6, ["", "", "{n}[M]", ""]), (6, ["", "", "{n}[M]", ""]), (6, ["", "", "{n}[M]", ""]), (9, ["", "", "{n}[B]", ""]), (9, ["", "", "{n}[B]", ""]), (9, ["", "", "{n}[B]", ""]), (12, ["", "", "{n}[T]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [thousand]", ""]), (3, ["", "", "{n} [thousand]", ""]), (3, ["", "", "{n} [thousand]", ""]), (6, ["", "", "{n} [million]", ""]), (6, ["", "", "{n} [million]", ""]), (6, ["", "", "{n} [million]", ""]), (9, ["", "", "{n} [billion]", ""]), (9, ["", "", "{n} [billion]", ""]), (9, ["", "", "{n} [billion]", ""]), (12, ["", "", "{n} [trillion]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "A$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US dollar", "US dollars", "US dollars"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["Japanese yen", "Japanese yen", "Japanese yen"]), ("GBP", ["British pound", "British pounds", "British pounds"]), ("CNY", ["Chinese yuan", "Chinese yuan", "Chinese yuan"]), ("INR", ["Indian rupee", "Indian rupees", "Indian rupees"]), ("CHF", ["Swiss franc", "Swiss francs", "Swiss francs"]), ("CAD", ["Canadian dollar", "Canadian dollars", "Canadian dollars"]), ("AUD", ["Australian dollar", "Australian dollars", "Australian dollars"]), ("NZD", ["New Zealand dollar", "New Zealand dollars", "New Zealand dollars"]), ("HKD", ["Hong Kong dollar", "Hong Kong dollars", "Hong Kong dollars"]), ("TWD", ["New Taiwan dollar", "New Taiwan dollars", "New Taiwan dollars"]), ("KRW", ["South Korean won", "South Korean won", "South Korean won"]), ("SGD", ["Singapore dollar", "Singapore dollars", "Singapore dollars"]), ("SEK", ["Swedish krona", "Swedish kronor", "Swedish kronor"]), ("NOK", ["Norwegian krone", "Norwegian kroner", "Norwegian kroner"]), ("DKK", ["Danish krone", "Danish kroner", "Danish kroner"]), ("PLN", ["Polish zloty", "Polish zlotys", "Polish zlotys"]), ("CZK", ["Czech koruna", "Czech korunas", "Czech korunas"]), ("HUF", ["Hungarian forint", "Hungarian forints", "Hungarian forints"]), ("RUB", ["Russian ruble", "Russian rubles", "Russian rubles"]), ("BRL", ["Brazilian real", "Brazilian reals", "Brazilian reals"]), ("MXN", ["Mexican peso", "Mexican pesos", "Mexican pesos"]), ("ZAR", ["South African rand", "South African rand", "South African rand"]), ("TRY", ["Turkish lira", "Turkish Lira", "Turkish Lira"]), ("ILS", ["Israeli new shekel", "Israeli new shekels", "Israeli new shekels"]), ("THB", ["Thai baht", "Thai baht", "Thai baht"]), ("IDR", ["Indonesian rupiah", "Indonesian rupiahs", "Indonesian rupiahs"]), ("KWD", ["Kuwaiti dinar", "Kuwaiti dinars", "Kuwaiti dinars"]), ("BHD", ["Bahraini dinar", "Bahraini dinars", "Bahraini dinars"])],
};

#[rustfmt::skip]
pub(super) static NUM_EN_GB: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::English,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["one", "two", "few", "other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}[k]", ""]), (3, ["", "", "{n}[k]", ""]), (3, ["", "", "{n}[k]", ""]), (6, ["", "", "{n}[m]", ""]), (6, ["", "", "{n}[m]", ""]), (6, ["", "", "{n}[m]", ""]), (9, ["", "", "{n}[bn]", ""]), (9, ["", "", "{n}[bn]", ""]), (9, ["", "", "{n}[bn]", ""]), (12, ["", "", "{n}[tn]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [thousand]", ""]), (3, ["", "", "{n} [thousand]", ""]), (3, ["", "", "{n} [thousand]", ""]), (6, ["", "", "{n} [million]", ""]), (6, ["", "", "{n} [million]", ""]), (6, ["", "", "{n} [million]", ""]), (9, ["", "", "{n} [billion]", ""]), (9, ["", "", "{n} [billion]", ""]), (9, ["", "", "{n} [billion]", ""]), (12, ["", "", "{n} [trillion]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "US$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JP\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "A$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US dollar", "US dollars", "US dollars"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["Japanese yen", "Japanese yen", "Japanese yen"]), ("GBP", ["British pound", "British pounds", "British pounds"]), ("CNY", ["Chinese yuan", "Chinese yuan", "Chinese yuan"]), ("INR", ["Indian rupee", "Indian rupees", "Indian rupees"]), ("CHF", ["Swiss franc", "Swiss francs", "Swiss francs"]), ("CAD", ["Canadian dollar", "Canadian dollars", "Canadian dollars"]), ("AUD", ["Australian dollar", "Australian dollars", "Australian dollars"]), ("NZD", ["New Zealand dollar", "New Zealand dollars", "New Zealand dollars"]), ("HKD", ["Hong Kong dollar", "Hong Kong dollars", "Hong Kong dollars"]), ("TWD", ["New Taiwan dollar", "New Taiwan dollars", "New Taiwan dollars"]), ("KRW", ["South Korean won", "South Korean won", "South Korean won"]), ("SGD", ["Singapore dollar", "Singapore dollars", "Singapore dollars"]), ("SEK", ["Swedish krona", "Swedish kronor", "Swedish kronor"]), ("NOK", ["Norwegian krone", "Norwegian kroner", "Norwegian kroner"]), ("DKK", ["Danish krone", "Danish kroner", "Danish kroner"]), ("PLN", ["Polish zloty", "Polish zlotys", "Polish zlotys"]), ("CZK", ["Czech koruna", "Czech korunas", "Czech korunas"]), ("HUF", ["Hungarian forint", "Hungarian forints", "Hungarian forints"]), ("RUB", ["Russian rouble", "Russian roubles", "Russian roubles"]), ("BRL", ["Brazilian real", "Brazilian reals", "Brazilian reals"]), ("MXN", ["Mexican peso", "Mexican pesos", "Mexican pesos"]), ("ZAR", ["South African rand", "South African rand", "South African rand"]), ("TRY", ["Turkish lira", "Turkish Lira", "Turkish Lira"]), ("ILS", ["Israeli new shekel", "Israeli new shekels", "Israeli new shekels"]), ("THB", ["Thai baht", "Thai baht", "Thai baht"]), ("IDR", ["Indonesian rupiah", "Indonesian rupiahs", "Indonesian rupiahs"]), ("KWD", ["Kuwaiti dinar", "Kuwaiti dinars", "Kuwaiti dinars"]), ("BHD", ["Bahraini dinar", "Bahraini dinars", "Bahraini dinars"])],
};

#[rustfmt::skip]
pub(super) static NUM_EN_IN: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 2], [3, 2], [3, 2], [3, 3], [3, 2]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::English,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["one", "two", "few", "other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}[K]", ""]), (3, ["", "", "{n}[K]", ""]), (5, ["", "", "{n}[L]", ""]), (5, ["", "", "{n}[L]", ""]), (7, ["", "", "{n}[Cr]", ""]), (7, ["", "", "{n}[Cr]", ""]), (7, ["", "", "{n}[Cr]", ""]), (10, ["", "", "{n}[KCr]", ""]), (10, ["", "", "{n}[KCr]", ""]), (12, ["", "", "{n}[LCr]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [thousand]", ""]), (3, ["", "", "{n} [thousand]", ""]), (5, ["", "", "{n}\u{202f}[lakh]", ""]), (5, ["", "", "{n}\u{202f}[lakh]", ""]), (7, ["", "", "{n}\u{202f}[crore]", ""]), (7, ["", "", "{n}\u{202f}[crore]", ""]), (7, ["", "", "{n}\u{202f}[crore]", ""]), (7, ["", "", "{n}\u{202f}[crore]", ""]), (7, ["", "", "{n}\u{202f}[crore]", ""]), (12, ["", "", "{n}\u{202f}[lakh\u{202f}crore]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JP\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "A$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US dollar", "US dollars", "US dollars"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["Japanese yen", "Japanese yen", "Japanese yen"]), ("GBP", ["British pound", "British pounds", "British pounds"]), ("CNY", ["Chinese yuan", "Chinese yuan", "Chinese yuan"]), ("INR", ["Indian rupee", "Indian rupees", "Indian rupees"]), ("CHF", ["Swiss franc", "Swiss francs", "Swiss francs"]), ("CAD", ["Canadian dollar", "Canadian dollars", "Canadian dollars"]), ("AUD", ["Australian dollar", "Australian dollars", "Australian dollars"]), ("NZD", ["New Zealand dollar", "New Zealand dollars", "New Zealand dollars"]), ("HKD", ["Hong Kong dollar", "Hong Kong dollars", "Hong Kong dollars"]), ("TWD", ["New Taiwan dollar", "New Taiwan dollars", "New Taiwan dollars"]), ("KRW", ["South Korean won", "South Korean won", "South Korean won"]), ("SGD", ["Singapore dollar", "Singapore dollars", "Singapore dollars"]), ("SEK", ["Swedish krona", "Swedish kronor", "Swedish kronor"]), ("NOK", ["Norwegian krone", "Norwegian kroner", "Norwegian kroner"]), ("DKK", ["Danish krone", "Danish kroner", "Danish kroner"]), ("PLN", ["Polish zloty", "Polish zlotys", "Polish zlotys"]), ("CZK", ["Czech koruna", "Czech korunas", "Czech korunas"]), ("HUF", ["Hungarian forint", "Hungarian forints", "Hungarian forints"]), ("RUB", ["Russian rouble", "Russian roubles", "Russian roubles"]), ("BRL", ["Brazilian real", "Brazilian reals", "Brazilian reals"]), ("MXN", ["Mexican peso", "Mexican pesos", "Mexican pesos"]), ("ZAR", ["South African rand", "South African rand", "South African rand"]), ("TRY", ["Turkish lira", "Turkish Lira", "Turkish Lira"]), ("ILS", ["Israeli new shekel", "Israeli new shekels", "Israeli new shekels"]), ("THB", ["Thai baht", "Thai baht", "Thai baht"]), ("IDR", ["Indonesian rupiah", "Indonesian rupiahs", "Indonesian rupiahs"]), ("KWD", ["Kuwaiti dinar", "Kuwaiti dinars", "Kuwaiti dinars"]), ("BHD", ["Bahraini dinar", "Bahraini dinars", "Bahraini dinars"])],
};

#[rustfmt::skip]
pub(super) static NUM_DE: NumberLocale = NumberLocale {
    decimal: ",",
    group: ".",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: ".",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::Other,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["other"],
    plural_ranges: &[("other", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (12, ["", "", "{n}\u{a0}[Bio.]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (12, ["{n} [Billion]", "", "{n} [Billionen]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AU$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "\u{e3f}", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US-Dollar", "US-Dollar", "US-Dollar"]), ("EUR", ["Euro", "Euro", "Euro"]), ("JPY", ["Japanischer Yen", "Japanische Yen", "Japanische Yen"]), ("GBP", ["Britisches Pfund", "Britische Pfund", "Britische Pfund"]), ("CNY", ["Chinesischer Yuan", "Renminbi Yuan", "Renminbi Yuan"]), ("INR", ["Indische Rupie", "Indische Rupien", "Indische Rupien"]), ("CHF", ["Schweizer Franken", "Schweizer Franken", "Schweizer Franken"]), ("CAD", ["Kanadischer Dollar", "Kanadische Dollar", "Kanadische Dollar"]), ("AUD", ["Australischer Dollar", "Australische Dollar", "Australische Dollar"]), ("NZD", ["Neuseeland-Dollar", "Neuseeland-Dollar", "Neuseeland-Dollar"]), ("HKD", ["Hongkong-Dollar", "Hongkong-Dollar", "Hongkong-Dollar"]), ("TWD", ["Neuer Taiwan-Dollar", "Neue Taiwan-Dollar", "Neue Taiwan-Dollar"]), ("KRW", ["S\u{fc}dkoreanischer Won", "S\u{fc}dkoreanische Won", "S\u{fc}dkoreanische Won"]), ("SGD", ["Singapur-Dollar", "Singapur-Dollar", "Singapur-Dollar"]), ("SEK", ["Schwedische Krone", "Schwedische Kronen", "Schwedische Kronen"]), ("NOK", ["Norwegische Krone", "Norwegische Kronen", "Norwegische Kronen"]), ("DKK", ["D\u{e4}nische Krone", "D\u{e4}nische Kronen", "D\u{e4}nische Kronen"]), ("PLN", ["Polnischer Z\u{142}oty", "Polnische Z\u{142}oty", "Polnische Z\u{142}oty"]), ("CZK", ["Tschechische Krone", "Tschechische Kronen", "Tschechische Kronen"]), ("HUF", ["Ungarischer Forint", "Ungarische Forint", "Ungarische Forint"]), ("RUB", ["Russischer Rubel", "Russische Rubel", "Russische Rubel"]), ("BRL", ["Brasilianischer Real", "Brasilianische Real", "Brasilianische Real"]), ("MXN", ["Mexikanischer Peso", "Mexikanische Pesos", "Mexikanische Pesos"]), ("ZAR", ["S\u{fc}dafrikanischer Rand", "S\u{fc}dafrikanische Rand", "S\u{fc}dafrikanische Rand"]), ("TRY", ["T\u{fc}rkische Lira", "T\u{fc}rkische Lira", "T\u{fc}rkische Lira"]), ("ILS", ["Israelischer Neuer Schekel", "Israelische Neue Schekel", "Israelische Neue Schekel"]), ("THB", ["Thail\u{e4}ndischer Baht", "Thail\u{e4}ndische Baht", "Thail\u{e4}ndische Baht"]), ("IDR", ["Indonesische Rupiah", "Indonesische Rupiah", "Indonesische Rupiah"]), ("KWD", ["Kuwait-Dinar", "Kuwait-Dinar", "Kuwait-Dinar"]), ("BHD", ["Bahrain-Dinar", "Bahrain-Dinar", "Bahrain-Dinar"])],
};

#[rustfmt::skip]
pub(super) static NUM_DE_AT: NumberLocale = NumberLocale {
    decimal: ",",
    group: "\u{a0}",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: ".",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::Other,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["other"],
    plural_ranges: &[("other", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (12, ["", "", "{n}\u{a0}[Bio.]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (12, ["{n} [Billion]", "", "{n} [Billionen]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{c}\u{a0}{n}", "{-}{c}\u{a0}{n}", "{+}{c}\u{a0}{n}"],
    accounting_pattern: ["{c}\u{a0}{n}", "{-}{c}\u{a0}{n}", "{+}{c}\u{a0}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AU$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "\u{e3f}", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US-Dollar", "US-Dollar", "US-Dollar"]), ("EUR", ["Euro", "Euro", "Euro"]), ("JPY", ["Japanischer Yen", "Japanische Yen", "Japanische Yen"]), ("GBP", ["Britisches Pfund", "Britische Pfund", "Britische Pfund"]), ("CNY", ["Chinesischer Yuan", "Renminbi Yuan", "Renminbi Yuan"]), ("INR", ["Indische Rupie", "Indische Rupien", "Indische Rupien"]), ("CHF", ["Schweizer Franken", "Schweizer Franken", "Schweizer Franken"]), ("CAD", ["Kanadischer Dollar", "Kanadische Dollar", "Kanadische Dollar"]), ("AUD", ["Australischer Dollar", "Australische Dollar", "Australische Dollar"]), ("NZD", ["Neuseeland-Dollar", "Neuseeland-Dollar", "Neuseeland-Dollar"]), ("HKD", ["Hongkong-Dollar", "Hongkong-Dollar", "Hongkong-Dollar"]), ("TWD", ["Neuer Taiwan-Dollar", "Neue Taiwan-Dollar", "Neue Taiwan-Dollar"]), ("KRW", ["S\u{fc}dkoreanischer Won", "S\u{fc}dkoreanische Won", "S\u{fc}dkoreanische Won"]), ("SGD", ["Singapur-Dollar", "Singapur-Dollar", "Singapur-Dollar"]), ("SEK", ["Schwedische Krone", "Schwedische Kronen", "Schwedische Kronen"]), ("NOK", ["Norwegische Krone", "Norwegische Kronen", "Norwegische Kronen"]), ("DKK", ["D\u{e4}nische Krone", "D\u{e4}nische Kronen", "D\u{e4}nische Kronen"]), ("PLN", ["Polnischer Z\u{142}oty", "Polnische Z\u{142}oty", "Polnische Z\u{142}oty"]), ("CZK", ["Tschechische Krone", "Tschechische Kronen", "Tschechische Kronen"]), ("HUF", ["Ungarischer Forint", "Ungarische Forint", "Ungarische Forint"]), ("RUB", ["Russischer Rubel", "Russische Rubel", "Russische Rubel"]), ("BRL", ["Brasilianischer Real", "Brasilianische Real", "Brasilianische Real"]), ("MXN", ["Mexikanischer Peso", "Mexikanische Pesos", "Mexikanische Pesos"]), ("ZAR", ["S\u{fc}dafrikanischer Rand", "S\u{fc}dafrikanische Rand", "S\u{fc}dafrikanische Rand"]), ("TRY", ["T\u{fc}rkische Lira", "T\u{fc}rkische Lira", "T\u{fc}rkische Lira"]), ("ILS", ["Israelischer Neuer Schekel", "Israelische Neue Schekel", "Israelische Neue Schekel"]), ("THB", ["Thail\u{e4}ndischer Baht", "Thail\u{e4}ndische Baht", "Thail\u{e4}ndische Baht"]), ("IDR", ["Indonesische Rupiah", "Indonesische Rupiah", "Indonesische Rupiah"]), ("KWD", ["Kuwait-Dinar", "Kuwait-Dinar", "Kuwait-Dinar"]), ("BHD", ["Bahrain-Dinar", "Bahrain-Dinar", "Bahrain-Dinar"])],
};

#[rustfmt::skip]
pub(super) static NUM_DE_CH: NumberLocale = NumberLocale {
    decimal: ".",
    group: "'",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: "'",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::Other,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["other"],
    plural_ranges: &[("other", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (6, ["", "", "{n}\u{a0}[Mio.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (9, ["", "", "{n}\u{a0}[Mrd.]", ""]), (12, ["", "", "{n}\u{a0}[Bio.]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (3, ["", "", "{n} [Tausend]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (6, ["{n} [Million]", "", "{n} [Millionen]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (9, ["{n} [Milliarde]", "", "{n} [Milliarden]", ""]), (12, ["{n} [Billion]", "", "{n} [Billionen]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{c}\u{a0}{n}", "{c}{-}{n}", "{c}{+}{n}"],
    accounting_pattern: ["{c}\u{a0}{n}", "{c}{-}{n}", "{c}{+}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$", "$"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AU$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "\u{e3f}", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["US-Dollar", "US-Dollar", "US-Dollar"]), ("EUR", ["Euro", "Euro", "Euro"]), ("JPY", ["Japanischer Yen", "Japanische Yen", "Japanische Yen"]), ("GBP", ["Britisches Pfund", "Britische Pfund", "Britische Pfund"]), ("CNY", ["Chinesischer Yuan", "Renminbi Yuan", "Renminbi Yuan"]), ("INR", ["Indische Rupie", "Indische Rupien", "Indische Rupien"]), ("CHF", ["Schweizer Franken", "Schweizer Franken", "Schweizer Franken"]), ("CAD", ["Kanadischer Dollar", "Kanadische Dollar", "Kanadische Dollar"]), ("AUD", ["Australischer Dollar", "Australische Dollar", "Australische Dollar"]), ("NZD", ["Neuseeland-Dollar", "Neuseeland-Dollar", "Neuseeland-Dollar"]), ("HKD", ["Hongkong-Dollar", "Hongkong-Dollar", "Hongkong-Dollar"]), ("TWD", ["Neuer Taiwan-Dollar", "Neue Taiwan-Dollar", "Neue Taiwan-Dollar"]), ("KRW", ["S\u{fc}dkoreanischer Won", "S\u{fc}dkoreanische Won", "S\u{fc}dkoreanische Won"]), ("SGD", ["Singapur-Dollar", "Singapur-Dollar", "Singapur-Dollar"]), ("SEK", ["Schwedische Krone", "Schwedische Kronen", "Schwedische Kronen"]), ("NOK", ["Norwegische Krone", "Norwegische Kronen", "Norwegische Kronen"]), ("DKK", ["D\u{e4}nische Krone", "D\u{e4}nische Kronen", "D\u{e4}nische Kronen"]), ("PLN", ["Polnischer Z\u{142}oty", "Polnische Z\u{142}oty", "Polnische Z\u{142}oty"]), ("CZK", ["Tschechische Krone", "Tschechische Kronen", "Tschechische Kronen"]), ("HUF", ["Ungarischer Forint", "Ungarische Forint", "Ungarische Forint"]), ("RUB", ["Russischer Rubel", "Russische Rubel", "Russische Rubel"]), ("BRL", ["Brasilianischer Real", "Brasilianische Real", "Brasilianische Real"]), ("MXN", ["Mexikanischer Peso", "Mexikanische Pesos", "Mexikanische Pesos"]), ("ZAR", ["S\u{fc}dafrikanischer Rand", "S\u{fc}dafrikanische Rand", "S\u{fc}dafrikanische Rand"]), ("TRY", ["T\u{fc}rkische Lira", "T\u{fc}rkische Lira", "T\u{fc}rkische Lira"]), ("ILS", ["Israelischer Neuer Schekel", "Israelische Neue Schekel", "Israelische Neue Schekel"]), ("THB", ["Thail\u{e4}ndischer Baht", "Thail\u{e4}ndische Baht", "Thail\u{e4}ndische Baht"]), ("IDR", ["Indonesische Rupiah", "Indonesische Rupiah", "Indonesische Rupiah"]), ("KWD", ["Kuwait-Dinar", "Kuwait-Dinar", "Kuwait-Dinar"]), ("BHD", ["Bahrain-Dinar", "Bahrain-Dinar", "Bahrain-Dinar"])],
};

#[rustfmt::skip]
pub(super) static NUM_FR: NumberLocale = NumberLocale {
    decimal: ",",
    group: "\u{202f}",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: "\u{202f}",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneFrench,
    ordinal: Ordinal::French,
    cardinal_categories: &["one", "many", "other"],
    ordinal_categories: &["one", "other"],
    plural_ranges: &[("one", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (12, ["", "", "{n}\u{a0}[Bn]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["{n} [millier]", "", "{n} [mille]", "[mille]"]), (3, ["{n} [millier]", "", "{n} [mille]", ""]), (3, ["{n} [millier]", "", "{n} [mille]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (12, ["{n} [billion]", "", "{n} [billions]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "({n}\u{a0}{c})", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$US", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JPY", "\u{a5}"), ("GBP", "\u{a3}GB", "\u{a3}"), ("CNY", "CNY", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "$CA", "$"), ("AUD", "$AU", "$"), ("NZD", "$NZ", "$"), ("HKD", "HKD", "$"), ("TWD", "TWD", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "$SG", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "$MX", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["dollar des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["yen japonais", "yens japonais", "yens japonais"]), ("GBP", ["livre sterling", "livres sterling", "livres sterling"]), ("CNY", ["yuan renminbi chinois", "yuans renminbi chinois", "yuans renminbi chinois"]), ("INR", ["roupie indienne", "roupies indiennes", "roupies indiennes"]), ("CHF", ["franc suisse", "francs suisses", "francs suisses"]), ("CAD", ["dollar canadien", "dollars canadiens", "dollars canadiens"]), ("AUD", ["dollar australien", "dollars australiens", "dollars australiens"]), ("NZD", ["dollar n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais"]), ("HKD", ["dollar de Hong Kong", "dollars de Hong Kong", "dollars de Hong Kong"]), ("TWD", ["nouveau dollar ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais"]), ("KRW", ["won sud-cor\u{e9}en", "wons sud-cor\u{e9}ens", "wons sud-cor\u{e9}ens"]), ("SGD", ["dollar de Singapour", "dollars de Singapour", "dollars de Singapour"]), ("SEK", ["couronne su\u{e9}doise", "couronnes su\u{e9}doises", "couronnes su\u{e9}doises"]), ("NOK", ["couronne norv\u{e9}gienne", "couronnes norv\u{e9}giennes", "couronnes norv\u{e9}giennes"]), ("DKK", ["couronne danoise", "couronnes danoises", "couronnes danoises"]), ("PLN", ["zloty polonais", "zlotys polonais", "zlotys polonais"]), ("CZK", ["couronne tch\u{e8}que", "couronnes tch\u{e8}ques", "couronnes tch\u{e8}ques"]), ("HUF", ["forint hongrois", "forints hongrois", "forints hongrois"]), ("RUB", ["rouble russe", "roubles russes", "roubles russes"]), ("BRL", ["r\u{e9}al br\u{e9}silien", "r\u{e9}als br\u{e9}siliens", "r\u{e9}als br\u{e9}siliens"]), ("MXN", ["peso mexicain", "pesos mexicains", "pesos mexicains"]), ("ZAR", ["rand sud-africain", "rands sud-africains", "rands sud-africains"]), ("TRY", ["livre turque", "livres turques", "livres turques"]), ("ILS", ["nouveau shekel isra\u{e9}lien", "nouveaux shekels isra\u{e9}liens", "nouveaux shekels isra\u{e9}liens"]), ("THB", ["baht tha\u{ef}landais", "bahts tha\u{ef}landais", "bahts tha\u{ef}landais"]), ("IDR", ["roupie indon\u{e9}sienne", "roupies indon\u{e9}siennes", "roupies indon\u{e9}siennes"]), ("KWD", ["dinar kowe\u{ef}tien", "dinar kowe\u{ef}tiens", "dinar kowe\u{ef}tiens"]), ("BHD", ["dinar bahre\u{ef}ni", "dinars bahre\u{ef}nis", "dinars bahre\u{ef}nis"])],
};

#[rustfmt::skip]
pub(super) static NUM_FR_CA: NumberLocale = NumberLocale {
    decimal: ",",
    group: "\u{a0}",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: "\u{a0}",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneFrench,
    ordinal: Ordinal::French,
    cardinal_categories: &["one", "many", "other"],
    ordinal_categories: &["one", "other"],
    plural_ranges: &[("one", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (9, ["", "", "{n}\u{a0}[G]", ""]), (9, ["", "", "{n}\u{a0}[G]", ""]), (9, ["", "", "{n}\u{a0}[G]", ""]), (12, ["", "", "{n}\u{a0}[T]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [mille]", ""]), (3, ["", "", "{n} [mille]", ""]), (3, ["", "", "{n} [mille]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (12, ["{n} [billion]", "", "{n} [billions]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n}\u{a0}{u}", "{-}{n}\u{a0}{u}", "{+}{n}\u{a0}{u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "({n}\u{a0}{c})", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    symbols: &[("USD", "$\u{a0}US", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "INR", "\u{20b9}"), ("CAD", "$", "$"), ("AUD", "$\u{a0}AU", "$"), ("NZD", "$\u{a0}NZ", "$"), ("HKD", "$\u{a0}HK", "$"), ("TWD", "TWD", "NT$"), ("KRW", "KRW", "\u{20a9}"), ("SGD", "$\u{a0}SG", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MXN", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "ILS", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["dollar des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["yen japonais", "yens japonais", "yens japonais"]), ("GBP", ["livre sterling", "livres sterling", "livres sterling"]), ("CNY", ["yuan renminbi chinois", "yuans renminbi chinois", "yuans renminbi chinois"]), ("INR", ["roupie indienne", "roupies indiennes", "roupies indiennes"]), ("CHF", ["franc suisse", "francs suisses", "francs suisses"]), ("CAD", ["dollar canadien", "dollars canadiens", "dollars canadiens"]), ("AUD", ["dollar australien", "dollars australiens", "dollars australiens"]), ("NZD", ["dollar n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais"]), ("HKD", ["dollar de Hong Kong", "dollars de Hong Kong", "dollars de Hong Kong"]), ("TWD", ["nouveau dollar ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais"]), ("KRW", ["won sud-cor\u{e9}en", "wons sud-cor\u{e9}ens", "wons sud-cor\u{e9}ens"]), ("SGD", ["dollar de Singapour", "dollars de Singapour", "dollars de Singapour"]), ("SEK", ["couronne su\u{e9}doise", "couronnes su\u{e9}doises", "couronnes su\u{e9}doises"]), ("NOK", ["couronne norv\u{e9}gienne", "couronnes norv\u{e9}giennes", "couronnes norv\u{e9}giennes"]), ("DKK", ["couronne danoise", "couronnes danoises", "couronnes danoises"]), ("PLN", ["zloty polonais", "zlotys polonais", "zlotys polonais"]), ("CZK", ["couronne tch\u{e8}que", "couronnes tch\u{e8}ques", "couronnes tch\u{e8}ques"]), ("HUF", ["forint hongrois", "forints hongrois", "forints hongrois"]), ("RUB", ["rouble russe", "roubles russes", "roubles russes"]), ("BRL", ["r\u{e9}al br\u{e9}silien", "r\u{e9}als br\u{e9}siliens", "r\u{e9}als br\u{e9}siliens"]), ("MXN", ["peso mexicain", "pesos mexicains", "pesos mexicains"]), ("ZAR", ["rand sud-africain", "rands sud-africains", "rands sud-africains"]), ("TRY", ["livre turque", "livres turques", "livres turques"]), ("ILS", ["nouveau shekel isra\u{e9}lien", "nouveaux shekels isra\u{e9}liens", "nouveaux shekels isra\u{e9}liens"]), ("THB", ["baht tha\u{ef}landais", "bahts tha\u{ef}landais", "bahts tha\u{ef}landais"]), ("IDR", ["roupie indon\u{e9}sienne", "roupies indon\u{e9}siennes", "roupies indon\u{e9}siennes"]), ("KWD", ["dinar kowe\u{ef}tien", "dinar kowe\u{ef}tiens", "dinar kowe\u{ef}tiens"]), ("BHD", ["dinar bahre\u{ef}ni", "dinars bahre\u{ef}nis", "dinars bahre\u{ef}nis"])],
};

#[rustfmt::skip]
pub(super) static NUM_FR_CH: NumberLocale = NumberLocale {
    decimal: ",",
    group: "'",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: "'",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneFrench,
    ordinal: Ordinal::French,
    cardinal_categories: &["one", "many", "other"],
    ordinal_categories: &["one", "other"],
    plural_ranges: &[("one", "one", "one")],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (9, ["", "", "{n}\u{a0}[Md]", ""]), (12, ["", "", "{n}\u{a0}[Bn]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["{n} [millier]", "", "{n} [mille]", "[mille]"]), (3, ["{n} [millier]", "", "{n} [mille]", ""]), (3, ["{n} [millier]", "", "{n} [mille]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (6, ["{n} [million]", "", "{n} [millions]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (9, ["{n} [milliard]", "", "{n} [milliards]", ""]), (12, ["{n} [billion]", "", "{n} [billions]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "({n}\u{a0}{c})", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "$US", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JPY", "\u{a5}"), ("GBP", "\u{a3}GB", "\u{a3}"), ("CNY", "CNY", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "$CA", "$"), ("AUD", "$AU", "$"), ("NZD", "$NZ", "$"), ("HKD", "HKD", "$"), ("TWD", "TWD", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "$SG", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "$MX", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["dollar des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis", "dollars des \u{c9}tats-Unis"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["yen japonais", "yens japonais", "yens japonais"]), ("GBP", ["livre sterling", "livres sterling", "livres sterling"]), ("CNY", ["yuan renminbi chinois", "yuans renminbi chinois", "yuans renminbi chinois"]), ("INR", ["roupie indienne", "roupies indiennes", "roupies indiennes"]), ("CHF", ["franc suisse", "francs suisses", "francs suisses"]), ("CAD", ["dollar canadien", "dollars canadiens", "dollars canadiens"]), ("AUD", ["dollar australien", "dollars australiens", "dollars australiens"]), ("NZD", ["dollar n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais", "dollars n\u{e9}o-z\u{e9}landais"]), ("HKD", ["dollar de Hong Kong", "dollars de Hong Kong", "dollars de Hong Kong"]), ("TWD", ["nouveau dollar ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais", "nouveaux dollars ta\u{ef}wanais"]), ("KRW", ["won sud-cor\u{e9}en", "wons sud-cor\u{e9}ens", "wons sud-cor\u{e9}ens"]), ("SGD", ["dollar de Singapour", "dollars de Singapour", "dollars de Singapour"]), ("SEK", ["couronne su\u{e9}doise", "couronnes su\u{e9}doises", "couronnes su\u{e9}doises"]), ("NOK", ["couronne norv\u{e9}gienne", "couronnes norv\u{e9}giennes", "couronnes norv\u{e9}giennes"]), ("DKK", ["couronne danoise", "couronnes danoises", "couronnes danoises"]), ("PLN", ["zloty polonais", "zlotys polonais", "zlotys polonais"]), ("CZK", ["couronne tch\u{e8}que", "couronnes tch\u{e8}ques", "couronnes tch\u{e8}ques"]), ("HUF", ["forint hongrois", "forints hongrois", "forints hongrois"]), ("RUB", ["rouble russe", "roubles russes", "roubles russes"]), ("BRL", ["r\u{e9}al br\u{e9}silien", "r\u{e9}als br\u{e9}siliens", "r\u{e9}als br\u{e9}siliens"]), ("MXN", ["peso mexicain", "pesos mexicains", "pesos mexicains"]), ("ZAR", ["rand sud-africain", "rands sud-africains", "rands sud-africains"]), ("TRY", ["livre turque", "livres turques", "livres turques"]), ("ILS", ["nouveau shekel isra\u{e9}lien", "nouveaux shekels isra\u{e9}liens", "nouveaux shekels isra\u{e9}liens"]), ("THB", ["baht tha\u{ef}landais", "bahts tha\u{ef}landais", "bahts tha\u{ef}landais"]), ("IDR", ["roupie indon\u{e9}sienne", "roupies indon\u{e9}siennes", "roupies indon\u{e9}siennes"]), ("KWD", ["dinar kowe\u{ef}tien", "dinar kowe\u{ef}tiens", "dinar kowe\u{ef}tiens"]), ("BHD", ["dinar bahre\u{ef}ni", "dinars bahre\u{ef}nis", "dinars bahre\u{ef}nis"])],
};

#[rustfmt::skip]
pub(super) static NUM_ES: NumberLocale = NumberLocale {
    decimal: ",",
    group: ".",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: ".",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 2,
    plural: Plural::OneSpanish,
    ordinal: Ordinal::Other,
    cardinal_categories: &["one", "many", "other"],
    ordinal_categories: &["other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[mil]", ""]), (3, ["", "", "{n}\u{a0}[mil]", ""]), (3, ["", "", "{n}\u{a0}[mil]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (9, ["", "", "{n}\u{a0}[mil\u{a0}M]", ""]), (9, ["", "", "{n}\u{a0}[mil\u{a0}M]", ""]), (12, ["", "", "{n}\u{a0}[B]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [mil]", ""]), (3, ["", "", "{n} [mil]", ""]), (3, ["", "", "{n} [mil]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (12, ["{n} [bill\u{f3}n]", "", "{n} [billones]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n}\u{a0}{u}", "{-}{n}\u{a0}{u}", "{+}{n}\u{a0}{u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "US$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JPY", "\u{a5}"), ("GBP", "GBP", "\u{a3}"), ("CNY", "CNY", "\u{a5}"), ("INR", "INR", "\u{20b9}"), ("CAD", "CAD", "$"), ("AUD", "AUD", "$"), ("NZD", "NZD", "$"), ("HKD", "HKD", "$"), ("TWD", "TWD", "NT$"), ("KRW", "KRW", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "BRL", "R$"), ("MXN", "MXN", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "ILS", "\u{20aa}"), ("THB", "\u{e3f}", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["d\u{f3}lar estadounidense", "d\u{f3}lares estadounidenses", "d\u{f3}lares estadounidenses"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["yen japon\u{e9}s", "yenes japoneses", "yenes japoneses"]), ("GBP", ["libra esterlina", "libras esterlinas", "libras esterlinas"]), ("CNY", ["yuan renminbi", "yuanes renminbi", "yuanes renminbi"]), ("INR", ["rupia india", "rupias indias", "rupias indias"]), ("CHF", ["franco suizo", "francos suizos", "francos suizos"]), ("CAD", ["d\u{f3}lar canadiense", "d\u{f3}lares canadienses", "d\u{f3}lares canadienses"]), ("AUD", ["d\u{f3}lar australiano", "d\u{f3}lares australianos", "d\u{f3}lares australianos"]), ("NZD", ["d\u{f3}lar neozeland\u{e9}s", "d\u{f3}lares neozelandeses", "d\u{f3}lares neozelandeses"]), ("HKD", ["d\u{f3}lar hongkon\u{e9}s", "d\u{f3}lares hongkoneses", "d\u{f3}lares hongkoneses"]), ("TWD", ["nuevo d\u{f3}lar taiwan\u{e9}s", "nuevos d\u{f3}lares taiwaneses", "nuevos d\u{f3}lares taiwaneses"]), ("KRW", ["won surcoreano", "wons surcoreanos", "wons surcoreanos"]), ("SGD", ["d\u{f3}lar singapurense", "d\u{f3}lares singapurenses", "d\u{f3}lares singapurenses"]), ("SEK", ["corona sueca", "coronas suecas", "coronas suecas"]), ("NOK", ["corona noruega", "coronas noruegas", "coronas noruegas"]), ("DKK", ["corona danesa", "coronas danesas", "coronas danesas"]), ("PLN", ["esloti polaco", "eslotis polacos", "eslotis polacos"]), ("CZK", ["corona checa", "coronas checas", "coronas checas"]), ("HUF", ["forinto h\u{fa}ngaro", "forintos h\u{fa}ngaros", "forintos h\u{fa}ngaros"]), ("RUB", ["rublo ruso", "rublos rusos", "rublos rusos"]), ("BRL", ["real brasile\u{f1}o", "reales brasile\u{f1}os", "reales brasile\u{f1}os"]), ("MXN", ["peso mexicano", "pesos mexicanos", "pesos mexicanos"]), ("ZAR", ["rand sudafricano", "rands sudafricanos", "rands sudafricanos"]), ("TRY", ["lira turca", "liras turcas", "liras turcas"]), ("ILS", ["nuevo s\u{e9}quel israel\u{ed}", "nuevos s\u{e9}queles israel\u{ed}es", "nuevos s\u{e9}queles israel\u{ed}es"]), ("THB", ["bat tailand\u{e9}s", "bats tailandeses", "bats tailandeses"]), ("IDR", ["rupia indonesia", "rupias indonesias", "rupias indonesias"]), ("KWD", ["dinar kuwait\u{ed}", "dinares kuwait\u{ed}es", "dinares kuwait\u{ed}es"]), ("BHD", ["dinar barein\u{ed}", "dinares barein\u{ed}es", "dinares barein\u{ed}es"])],
};

#[rustfmt::skip]
pub(super) static NUM_ES_MX: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneSpanish,
    ordinal: Ordinal::Other,
    cardinal_categories: &["one", "many", "other"],
    ordinal_categories: &["other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (3, ["", "", "{n}\u{a0}[k]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (6, ["", "", "{n}\u{a0}[M]", ""]), (9, ["", "", "{n}\u{a0}[mil\u{a0}M]", ""]), (9, ["", "", "{n}\u{a0}[mil\u{a0}M]", ""]), (12, ["", "", "{n}\u{a0}[B]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [mil]", ""]), (3, ["", "", "{n} [mil]", ""]), (3, ["", "", "{n} [mil]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (6, ["{n} [mill\u{f3}n]", "", "{n} [millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (9, ["", "", "{n} [mil millones]", ""]), (12, ["{n} [bill\u{f3}n]", "", "{n} [billones]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}\u{a0}{u}", "{-}{n}\u{a0}{u}", "{+}{n}\u{a0}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "USD", "$"), ("EUR", "EUR", "\u{20ac}"), ("JPY", "JPY", "\u{a5}"), ("GBP", "GBP", "\u{a3}"), ("CNY", "CNY", "\u{a5}"), ("INR", "INR", "\u{20b9}"), ("CAD", "CAD", "$"), ("AUD", "AUD", "$"), ("NZD", "NZD", "$"), ("HKD", "HKD", "$"), ("TWD", "TWD", "NT$"), ("KRW", "KRW", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "BRL", "R$"), ("MXN", "$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "ILS", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["d\u{f3}lar estadounidense", "d\u{f3}lares estadounidenses", "d\u{f3}lares estadounidenses"]), ("EUR", ["euro", "euros", "euros"]), ("JPY", ["yen japon\u{e9}s", "yenes japoneses", "yenes japoneses"]), ("GBP", ["libra esterlina", "libras esterlinas", "libras esterlinas"]), ("CNY", ["yuan renminbi", "yuanes renminbi", "yuanes renminbi"]), ("INR", ["rupia india", "rupias indias", "rupias indias"]), ("CHF", ["franco suizo", "francos suizos", "francos suizos"]), ("CAD", ["d\u{f3}lar canadiense", "d\u{f3}lares canadienses", "d\u{f3}lares canadienses"]), ("AUD", ["d\u{f3}lar australiano", "d\u{f3}lares australianos", "d\u{f3}lares australianos"]), ("NZD", ["d\u{f3}lar neozeland\u{e9}s", "d\u{f3}lares neozelandeses", "d\u{f3}lares neozelandeses"]), ("HKD", ["d\u{f3}lar hongkon\u{e9}s", "d\u{f3}lares hongkoneses", "d\u{f3}lares hongkoneses"]), ("TWD", ["nuevo d\u{f3}lar taiwan\u{e9}s", "nuevos d\u{f3}lares taiwaneses", "nuevos d\u{f3}lares taiwaneses"]), ("KRW", ["won surcoreano", "wons surcoreanos", "wons surcoreanos"]), ("SGD", ["d\u{f3}lar singapurense", "d\u{f3}lares singapurenses", "d\u{f3}lares singapurenses"]), ("SEK", ["corona sueca", "coronas suecas", "coronas suecas"]), ("NOK", ["corona noruega", "coronas noruegas", "coronas noruegas"]), ("DKK", ["corona danesa", "coronas danesas", "coronas danesas"]), ("PLN", ["esloti polaco", "eslotis polacos", "eslotis polacos"]), ("CZK", ["corona checa", "coronas checas", "coronas checas"]), ("HUF", ["forinto h\u{fa}ngaro", "forintos h\u{fa}ngaros", "forintos h\u{fa}ngaros"]), ("RUB", ["rublo ruso", "rublos rusos", "rublos rusos"]), ("BRL", ["real brasile\u{f1}o", "reales brasile\u{f1}os", "reales brasile\u{f1}os"]), ("MXN", ["peso mexicano", "pesos mexicanos", "pesos mexicanos"]), ("ZAR", ["rand sudafricano", "rands sudafricanos", "rands sudafricanos"]), ("TRY", ["lira turca", "liras turcas", "liras turcas"]), ("ILS", ["nuevo s\u{e9}quel israel\u{ed}", "nuevos s\u{e9}queles israel\u{ed}es", "nuevos s\u{e9}queles israel\u{ed}es"]), ("THB", ["baht tailand\u{e9}s", "bahts tailandeses", "bahts tailandeses"]), ("IDR", ["rupia indonesia", "rupias indonesias", "rupias indonesias"]), ("KWD", ["dinar kuwait\u{ed}", "dinares kuwait\u{ed}es", "dinares kuwait\u{ed}es"]), ("BHD", ["dinar barein\u{ed}", "dinares barein\u{ed}es", "dinares barein\u{ed}es"])],
};

#[rustfmt::skip]
pub(super) static NUM_SV: NumberLocale = NumberLocale {
    decimal: ",",
    group: "\u{a0}",
    minus: "\u{2212}",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ",",
    currency_group: "\u{a0}",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::OneIntegerOne,
    ordinal: Ordinal::Swedish,
    cardinal_categories: &["one", "other"],
    ordinal_categories: &["one", "other"],
    plural_ranges: &[],
    exponent: "\u{d7}10^",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n}\u{a0}[tn]", ""]), (3, ["", "", "{n}\u{a0}[tn]", ""]), (3, ["", "", "{n}\u{a0}[tn]", ""]), (6, ["", "", "{n}\u{a0}[mn]", ""]), (6, ["", "", "{n}\u{a0}[mn]", ""]), (6, ["", "", "{n}\u{a0}[mn]", ""]), (9, ["", "", "{n}\u{a0}[md]", ""]), (9, ["", "", "{n}\u{a0}[md]", ""]), (9, ["", "", "{n}\u{a0}[md]", ""]), (12, ["", "", "{n}\u{a0}[bn]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (3, ["", "", "{n} [tusen]", ""]), (3, ["", "", "{n} [tusen]", ""]), (3, ["", "", "{n} [tusen]", ""]), (6, ["{n} [miljon]", "", "{n} [miljoner]", ""]), (6, ["{n} [miljon]", "", "{n} [miljoner]", ""]), (6, ["{n} [miljon]", "", "{n} [miljoner]", ""]), (9, ["{n} [miljard]", "", "{n} [miljarder]", ""]), (9, ["{n} [miljard]", "", "{n} [miljarder]", ""]), (9, ["{n} [miljard]", "", "{n} [miljarder]", ""]), (12, ["{n} [biljon]", "", "{n} [biljoner]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}\u{a0}{%}", "{-}{n}\u{a0}{%}", "{+}{n}\u{a0}{%}"],
    compact_percent_pattern: ["{n} {u}", "{-}{n} {u}", "{+}{n} {u}"],
    currency_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    accounting_pattern: ["{n}\u{a0}{c}", "{-}{n}\u{a0}{c}", "{+}{n}\u{a0}{c}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "US$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JPY", "\u{a5}"), ("GBP", "GBP", "\u{a3}"), ("CNY", "CNY", "\u{a5}"), ("INR", "INR", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AUD", "$"), ("NZD", "NZD", "$"), ("HKD", "HKD", "$"), ("TWD", "TWD", "NT$"), ("KRW", "KRW", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "kr", "kr"), ("NOK", "Nkr", "kr"), ("DKK", "Dkr", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "BR$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["amerikansk dollar", "amerikanska dollar", "amerikanska dollar"]), ("EUR", ["euro", "euro", "euro"]), ("JPY", ["japansk yen", "japanska yen", "japanska yen"]), ("GBP", ["brittiskt pund", "brittiska pund", "brittiska pund"]), ("CNY", ["kinesisk yuan", "kinesiska yuan", "kinesiska yuan"]), ("INR", ["indisk rupie", "indiska rupier", "indiska rupier"]), ("CHF", ["schweizisk franc", "schweiziska franc", "schweiziska franc"]), ("CAD", ["kanadensisk dollar", "kanadensiska dollar", "kanadensiska dollar"]), ("AUD", ["australisk dollar", "australiska dollar", "australiska dollar"]), ("NZD", ["nyzeel\u{e4}ndsk dollar", "nyzeel\u{e4}ndska dollar", "nyzeel\u{e4}ndska dollar"]), ("HKD", ["Hongkongdollar", "Hongkongdollar", "Hongkongdollar"]), ("TWD", ["taiwanesisk dollar", "taiwanesiska dollar", "taiwanesiska dollar"]), ("KRW", ["sydkoreansk won", "sydkoreanska won", "sydkoreanska won"]), ("SGD", ["singaporiansk dollar", "singaporianska dollar", "singaporianska dollar"]), ("SEK", ["svensk krona", "svenska kronor", "svenska kronor"]), ("NOK", ["norsk krona", "norska kronor", "norska kronor"]), ("DKK", ["dansk krona", "danska kronor", "danska kronor"]), ("PLN", ["polsk zloty", "polska zloty", "polska zloty"]), ("CZK", ["tjeckisk koruna", "tjeckiska koruna", "tjeckiska koruna"]), ("HUF", ["ungersk forint", "ungerska forinter", "ungerska forinter"]), ("RUB", ["rysk rubel", "ryska rubel", "ryska rubel"]), ("BRL", ["brasiliansk real", "brasilianska real", "brasilianska real"]), ("MXN", ["mexikansk peso", "mexikanska pesos", "mexikanska pesos"]), ("ZAR", ["sydafrikansk rand", "sydafrikanska rand", "sydafrikanska rand"]), ("TRY", ["turkisk lira", "turkiska lira", "turkiska lira"]), ("ILS", ["israelisk ny shekel", "israeliska nya shekel", "israeliska nya shekel"]), ("THB", ["thail\u{e4}ndsk baht", "thail\u{e4}ndska baht", "thail\u{e4}ndska baht"]), ("IDR", ["indonesisk rupie", "indonesiska rupier", "indonesiska rupier"]), ("KWD", ["kuwaitisk dinar", "kuwaitiska dinarer", "kuwaitiska dinarer"]), ("BHD", ["bahrainsk dinar", "bahrainska dinarer", "bahrainska dinarer"])],
};

#[rustfmt::skip]
pub(super) static NUM_JA: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::Other,
    ordinal: Ordinal::Other,
    cardinal_categories: &["other"],
    ordinal_categories: &["other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (16, ["", "", "{n}[\u{4eac}]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""]), (16, ["", "", "{n}[\u{4eac}]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n}{c}", "{-}{n}{c}", "{+}{n}{c}"],
    symbols: &[("USD", "$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{ffe5}", "\u{ffe5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "\u{5143}", "\u{ffe5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "A$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["\u{7c73}\u{30c9}\u{30eb}", "\u{7c73}\u{30c9}\u{30eb}", "\u{7c73}\u{30c9}\u{30eb}"]), ("EUR", ["\u{30e6}\u{30fc}\u{30ed}", "\u{30e6}\u{30fc}\u{30ed}", "\u{30e6}\u{30fc}\u{30ed}"]), ("JPY", ["\u{5186}", "\u{5186}", "\u{5186}"]), ("GBP", ["\u{82f1}\u{56fd}\u{30dd}\u{30f3}\u{30c9}", "\u{82f1}\u{56fd}\u{30dd}\u{30f3}\u{30c9}", "\u{82f1}\u{56fd}\u{30dd}\u{30f3}\u{30c9}"]), ("CNY", ["\u{4e2d}\u{56fd}\u{4eba}\u{6c11}\u{5143}", "\u{4e2d}\u{56fd}\u{4eba}\u{6c11}\u{5143}", "\u{4e2d}\u{56fd}\u{4eba}\u{6c11}\u{5143}"]), ("INR", ["\u{30a4}\u{30f3}\u{30c9} \u{30eb}\u{30d4}\u{30fc}", "\u{30a4}\u{30f3}\u{30c9} \u{30eb}\u{30d4}\u{30fc}", "\u{30a4}\u{30f3}\u{30c9} \u{30eb}\u{30d4}\u{30fc}"]), ("CHF", ["\u{30b9}\u{30a4}\u{30b9} \u{30d5}\u{30e9}\u{30f3}", "\u{30b9}\u{30a4}\u{30b9} \u{30d5}\u{30e9}\u{30f3}", "\u{30b9}\u{30a4}\u{30b9} \u{30d5}\u{30e9}\u{30f3}"]), ("CAD", ["\u{30ab}\u{30ca}\u{30c0} \u{30c9}\u{30eb}", "\u{30ab}\u{30ca}\u{30c0} \u{30c9}\u{30eb}", "\u{30ab}\u{30ca}\u{30c0} \u{30c9}\u{30eb}"]), ("AUD", ["\u{30aa}\u{30fc}\u{30b9}\u{30c8}\u{30e9}\u{30ea}\u{30a2} \u{30c9}\u{30eb}", "\u{30aa}\u{30fc}\u{30b9}\u{30c8}\u{30e9}\u{30ea}\u{30a2} \u{30c9}\u{30eb}", "\u{30aa}\u{30fc}\u{30b9}\u{30c8}\u{30e9}\u{30ea}\u{30a2} \u{30c9}\u{30eb}"]), ("NZD", ["\u{30cb}\u{30e5}\u{30fc}\u{30b8}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30c9}\u{30eb}", "\u{30cb}\u{30e5}\u{30fc}\u{30b8}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30c9}\u{30eb}", "\u{30cb}\u{30e5}\u{30fc}\u{30b8}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30c9}\u{30eb}"]), ("HKD", ["\u{9999}\u{6e2f}\u{30c9}\u{30eb}", "\u{9999}\u{6e2f}\u{30c9}\u{30eb}", "\u{9999}\u{6e2f}\u{30c9}\u{30eb}"]), ("TWD", ["\u{65b0}\u{53f0}\u{6e7e}\u{30c9}\u{30eb}", "\u{65b0}\u{53f0}\u{6e7e}\u{30c9}\u{30eb}", "\u{65b0}\u{53f0}\u{6e7e}\u{30c9}\u{30eb}"]), ("KRW", ["\u{97d3}\u{56fd}\u{30a6}\u{30a9}\u{30f3}", "\u{97d3}\u{56fd}\u{30a6}\u{30a9}\u{30f3}", "\u{97d3}\u{56fd}\u{30a6}\u{30a9}\u{30f3}"]), ("SGD", ["\u{30b7}\u{30f3}\u{30ac}\u{30dd}\u{30fc}\u{30eb} \u{30c9}\u{30eb}", "\u{30b7}\u{30f3}\u{30ac}\u{30dd}\u{30fc}\u{30eb} \u{30c9}\u{30eb}", "\u{30b7}\u{30f3}\u{30ac}\u{30dd}\u{30fc}\u{30eb} \u{30c9}\u{30eb}"]), ("SEK", ["\u{30b9}\u{30a6}\u{30a7}\u{30fc}\u{30c7}\u{30f3} \u{30af}\u{30ed}\u{30fc}\u{30ca}", "\u{30b9}\u{30a6}\u{30a7}\u{30fc}\u{30c7}\u{30f3} \u{30af}\u{30ed}\u{30fc}\u{30ca}", "\u{30b9}\u{30a6}\u{30a7}\u{30fc}\u{30c7}\u{30f3} \u{30af}\u{30ed}\u{30fc}\u{30ca}"]), ("NOK", ["\u{30ce}\u{30eb}\u{30a6}\u{30a7}\u{30fc} \u{30af}\u{30ed}\u{30fc}\u{30cd}", "\u{30ce}\u{30eb}\u{30a6}\u{30a7}\u{30fc} \u{30af}\u{30ed}\u{30fc}\u{30cd}", "\u{30ce}\u{30eb}\u{30a6}\u{30a7}\u{30fc} \u{30af}\u{30ed}\u{30fc}\u{30cd}"]), ("DKK", ["\u{30c7}\u{30f3}\u{30de}\u{30fc}\u{30af} \u{30af}\u{30ed}\u{30fc}\u{30cd}", "\u{30c7}\u{30f3}\u{30de}\u{30fc}\u{30af} \u{30af}\u{30ed}\u{30fc}\u{30cd}", "\u{30c7}\u{30f3}\u{30de}\u{30fc}\u{30af} \u{30af}\u{30ed}\u{30fc}\u{30cd}"]), ("PLN", ["\u{30dd}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30ba}\u{30a6}\u{30a9}\u{30c6}\u{30a3}", "\u{30dd}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30ba}\u{30a6}\u{30a9}\u{30c6}\u{30a3}", "\u{30dd}\u{30fc}\u{30e9}\u{30f3}\u{30c9} \u{30ba}\u{30a6}\u{30a9}\u{30c6}\u{30a3}"]), ("CZK", ["\u{30c1}\u{30a7}\u{30b3} \u{30b3}\u{30eb}\u{30ca}", "\u{30c1}\u{30a7}\u{30b3} \u{30b3}\u{30eb}\u{30ca}", "\u{30c1}\u{30a7}\u{30b3} \u{30b3}\u{30eb}\u{30ca}"]), ("HUF", ["\u{30cf}\u{30f3}\u{30ac}\u{30ea}\u{30fc} \u{30d5}\u{30a9}\u{30ea}\u{30f3}\u{30c8}", "\u{30cf}\u{30f3}\u{30ac}\u{30ea}\u{30fc} \u{30d5}\u{30a9}\u{30ea}\u{30f3}\u{30c8}", "\u{30cf}\u{30f3}\u{30ac}\u{30ea}\u{30fc} \u{30d5}\u{30a9}\u{30ea}\u{30f3}\u{30c8}"]), ("RUB", ["\u{30ed}\u{30b7}\u{30a2} \u{30eb}\u{30fc}\u{30d6}\u{30eb}", "\u{30ed}\u{30b7}\u{30a2} \u{30eb}\u{30fc}\u{30d6}\u{30eb}", "\u{30ed}\u{30b7}\u{30a2} \u{30eb}\u{30fc}\u{30d6}\u{30eb}"]), ("BRL", ["\u{30d6}\u{30e9}\u{30b8}\u{30eb} \u{30ec}\u{30a2}\u{30eb}", "\u{30d6}\u{30e9}\u{30b8}\u{30eb} \u{30ec}\u{30a2}\u{30eb}", "\u{30d6}\u{30e9}\u{30b8}\u{30eb} \u{30ec}\u{30a2}\u{30eb}"]), ("MXN", ["\u{30e1}\u{30ad}\u{30b7}\u{30b3} \u{30da}\u{30bd}", "\u{30e1}\u{30ad}\u{30b7}\u{30b3} \u{30da}\u{30bd}", "\u{30e1}\u{30ad}\u{30b7}\u{30b3} \u{30da}\u{30bd}"]), ("ZAR", ["\u{5357}\u{30a2}\u{30d5}\u{30ea}\u{30ab} \u{30e9}\u{30f3}\u{30c9}", "\u{5357}\u{30a2}\u{30d5}\u{30ea}\u{30ab} \u{30e9}\u{30f3}\u{30c9}", "\u{5357}\u{30a2}\u{30d5}\u{30ea}\u{30ab} \u{30e9}\u{30f3}\u{30c9}"]), ("TRY", ["\u{30c8}\u{30eb}\u{30b3} \u{30ea}\u{30e9}", "\u{30c8}\u{30eb}\u{30b3} \u{30ea}\u{30e9}", "\u{30c8}\u{30eb}\u{30b3} \u{30ea}\u{30e9}"]), ("ILS", ["\u{30a4}\u{30b9}\u{30e9}\u{30a8}\u{30eb}\u{65b0}\u{30b7}\u{30a7}\u{30b1}\u{30eb}", "\u{30a4}\u{30b9}\u{30e9}\u{30a8}\u{30eb}\u{65b0}\u{30b7}\u{30a7}\u{30b1}\u{30eb}", "\u{30a4}\u{30b9}\u{30e9}\u{30a8}\u{30eb}\u{65b0}\u{30b7}\u{30a7}\u{30b1}\u{30eb}"]), ("THB", ["\u{30bf}\u{30a4} \u{30d0}\u{30fc}\u{30c4}", "\u{30bf}\u{30a4} \u{30d0}\u{30fc}\u{30c4}", "\u{30bf}\u{30a4} \u{30d0}\u{30fc}\u{30c4}"]), ("IDR", ["\u{30a4}\u{30f3}\u{30c9}\u{30cd}\u{30b7}\u{30a2} \u{30eb}\u{30d4}\u{30a2}", "\u{30a4}\u{30f3}\u{30c9}\u{30cd}\u{30b7}\u{30a2} \u{30eb}\u{30d4}\u{30a2}", "\u{30a4}\u{30f3}\u{30c9}\u{30cd}\u{30b7}\u{30a2} \u{30eb}\u{30d4}\u{30a2}"]), ("KWD", ["\u{30af}\u{30a6}\u{30a7}\u{30fc}\u{30c8} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}", "\u{30af}\u{30a6}\u{30a7}\u{30fc}\u{30c8} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}", "\u{30af}\u{30a6}\u{30a7}\u{30fc}\u{30c8} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}"]), ("BHD", ["\u{30d0}\u{30fc}\u{30ec}\u{30fc}\u{30f3} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}", "\u{30d0}\u{30fc}\u{30ec}\u{30fc}\u{30f3} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}", "\u{30d0}\u{30fc}\u{30ec}\u{30fc}\u{30f3} \u{30c7}\u{30a3}\u{30ca}\u{30fc}\u{30eb}"])],
};

#[rustfmt::skip]
pub(super) static NUM_ZH: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "NaN",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::Other,
    ordinal: Ordinal::Other,
    cardinal_categories: &["other"],
    ordinal_categories: &["other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (12, ["", "", "{n}[\u{4e07}\u{4ebf}]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (4, ["", "", "{n}[\u{4e07}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (8, ["", "", "{n}[\u{4ebf}]", ""]), (12, ["", "", "{n}[\u{4e07}\u{4ebf}]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n}{c}", "{-}{n}{c}", "{+}{n}{c}"],
    symbols: &[("USD", "US$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "JP\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AU$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "NT$", "NT$"), ("KRW", "\u{20a9}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["\u{7f8e}\u{5143}", "\u{7f8e}\u{5143}", "\u{7f8e}\u{5143}"]), ("EUR", ["\u{6b27}\u{5143}", "\u{6b27}\u{5143}", "\u{6b27}\u{5143}"]), ("JPY", ["\u{65e5}\u{5143}", "\u{65e5}\u{5143}", "\u{65e5}\u{5143}"]), ("GBP", ["\u{82f1}\u{9551}", "\u{82f1}\u{9551}", "\u{82f1}\u{9551}"]), ("CNY", ["\u{4eba}\u{6c11}\u{5e01}", "\u{4eba}\u{6c11}\u{5e01}", "\u{4eba}\u{6c11}\u{5e01}"]), ("INR", ["\u{5370}\u{5ea6}\u{5362}\u{6bd4}", "\u{5370}\u{5ea6}\u{5362}\u{6bd4}", "\u{5370}\u{5ea6}\u{5362}\u{6bd4}"]), ("CHF", ["\u{745e}\u{58eb}\u{6cd5}\u{90ce}", "\u{745e}\u{58eb}\u{6cd5}\u{90ce}", "\u{745e}\u{58eb}\u{6cd5}\u{90ce}"]), ("CAD", ["\u{52a0}\u{62ff}\u{5927}\u{5143}", "\u{52a0}\u{62ff}\u{5927}\u{5143}", "\u{52a0}\u{62ff}\u{5927}\u{5143}"]), ("AUD", ["\u{6fb3}\u{5927}\u{5229}\u{4e9a}\u{5143}", "\u{6fb3}\u{5927}\u{5229}\u{4e9a}\u{5143}", "\u{6fb3}\u{5927}\u{5229}\u{4e9a}\u{5143}"]), ("NZD", ["\u{65b0}\u{897f}\u{5170}\u{5143}", "\u{65b0}\u{897f}\u{5170}\u{5143}", "\u{65b0}\u{897f}\u{5170}\u{5143}"]), ("HKD", ["\u{6e2f}\u{5143}", "\u{6e2f}\u{5143}", "\u{6e2f}\u{5143}"]), ("TWD", ["\u{65b0}\u{53f0}\u{5e01}", "\u{65b0}\u{53f0}\u{5e01}", "\u{65b0}\u{53f0}\u{5e01}"]), ("KRW", ["\u{97e9}\u{5143}", "\u{97e9}\u{5143}", "\u{97e9}\u{5143}"]), ("SGD", ["\u{65b0}\u{52a0}\u{5761}\u{5143}", "\u{65b0}\u{52a0}\u{5761}\u{5143}", "\u{65b0}\u{52a0}\u{5761}\u{5143}"]), ("SEK", ["\u{745e}\u{5178}\u{514b}\u{6717}", "\u{745e}\u{5178}\u{514b}\u{6717}", "\u{745e}\u{5178}\u{514b}\u{6717}"]), ("NOK", ["\u{632a}\u{5a01}\u{514b}\u{6717}", "\u{632a}\u{5a01}\u{514b}\u{6717}", "\u{632a}\u{5a01}\u{514b}\u{6717}"]), ("DKK", ["\u{4e39}\u{9ea6}\u{514b}\u{6717}", "\u{4e39}\u{9ea6}\u{514b}\u{6717}", "\u{4e39}\u{9ea6}\u{514b}\u{6717}"]), ("PLN", ["\u{6ce2}\u{5170}\u{5179}\u{7f57}\u{63d0}", "\u{6ce2}\u{5170}\u{5179}\u{7f57}\u{63d0}", "\u{6ce2}\u{5170}\u{5179}\u{7f57}\u{63d0}"]), ("CZK", ["\u{6377}\u{514b}\u{514b}\u{6717}", "\u{6377}\u{514b}\u{514b}\u{6717}", "\u{6377}\u{514b}\u{514b}\u{6717}"]), ("HUF", ["\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}", "\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}", "\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}"]), ("RUB", ["\u{4fc4}\u{7f57}\u{65af}\u{5362}\u{5e03}", "\u{4fc4}\u{7f57}\u{65af}\u{5362}\u{5e03}", "\u{4fc4}\u{7f57}\u{65af}\u{5362}\u{5e03}"]), ("BRL", ["\u{5df4}\u{897f}\u{96f7}\u{4e9a}\u{5c14}", "\u{5df4}\u{897f}\u{96f7}\u{4e9a}\u{5c14}", "\u{5df4}\u{897f}\u{96f7}\u{4e9a}\u{5c14}"]), ("MXN", ["\u{58a8}\u{897f}\u{54e5}\u{6bd4}\u{7d22}", "\u{58a8}\u{897f}\u{54e5}\u{6bd4}\u{7d22}", "\u{58a8}\u{897f}\u{54e5}\u{6bd4}\u{7d22}"]), ("ZAR", ["\u{5357}\u{975e}\u{5170}\u{7279}", "\u{5357}\u{975e}\u{5170}\u{7279}", "\u{5357}\u{975e}\u{5170}\u{7279}"]), ("TRY", ["\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}", "\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}", "\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}"]), ("ILS", ["\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8c22}\u{514b}\u{5c14}", "\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8c22}\u{514b}\u{5c14}", "\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8c22}\u{514b}\u{5c14}"]), ("THB", ["\u{6cf0}\u{94e2}", "\u{6cf0}\u{94e2}", "\u{6cf0}\u{94e2}"]), ("IDR", ["\u{5370}\u{5ea6}\u{5c3c}\u{897f}\u{4e9a}\u{5362}\u{6bd4}", "\u{5370}\u{5ea6}\u{5c3c}\u{897f}\u{4e9a}\u{5362}\u{6bd4}", "\u{5370}\u{5ea6}\u{5c3c}\u{897f}\u{4e9a}\u{5362}\u{6bd4}"]), ("KWD", ["\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7eb3}\u{5c14}", "\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7eb3}\u{5c14}", "\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7eb3}\u{5c14}"]), ("BHD", ["\u{5df4}\u{6797}\u{7b2c}\u{7eb3}\u{5c14}", "\u{5df4}\u{6797}\u{7b2c}\u{7eb3}\u{5c14}", "\u{5df4}\u{6797}\u{7b2c}\u{7eb3}\u{5c14}"])],
};

#[rustfmt::skip]
pub(super) static NUM_ZH_TW: NumberLocale = NumberLocale {
    decimal: ".",
    group: ",",
    minus: "-",
    plus: "+",
    percent: "%",
    nan: "\u{975e}\u{6578}\u{503c}",
    infinity: "\u{221e}",
    currency_decimal: ".",
    currency_group: ",",
    groups: [[3, 3], [3, 3], [3, 3], [3, 3], [3, 3]],
    min_grouping: 1,
    plural: Plural::Other,
    ordinal: Ordinal::Other,
    cardinal_categories: &["other"],
    ordinal_categories: &["other"],
    plural_ranges: &[],
    exponent: "E",
    compact_short: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""])],
    compact_long: &[(0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (0, ["", "", "{n}", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (4, ["", "", "{n}[\u{842c}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (8, ["", "", "{n}[\u{5104}]", ""]), (12, ["", "", "{n}[\u{5146}]", ""])],
    decimal_pattern: ["{n}", "{-}{n}", "{+}{n}"],
    percent_pattern: ["{n}{%}", "{-}{n}{%}", "{+}{n}{%}"],
    compact_percent_pattern: ["{n}{u}", "{-}{n}{u}", "{+}{n}{u}"],
    currency_pattern: ["{c}{n}", "{-}{c}{n}", "{+}{c}{n}"],
    accounting_pattern: ["{c}{n}", "({c}{n})", "{+}{c}{n}"],
    name_pattern: ["{n} {c}", "{-}{n} {c}", "{+}{n} {c}"],
    symbols: &[("USD", "US$", "$"), ("EUR", "\u{20ac}", "\u{20ac}"), ("JPY", "\u{a5}", "\u{a5}"), ("GBP", "\u{a3}", "\u{a3}"), ("CNY", "CN\u{a5}", "\u{a5}"), ("INR", "\u{20b9}", "\u{20b9}"), ("CAD", "CA$", "$"), ("AUD", "AU$", "$"), ("NZD", "NZ$", "$"), ("HKD", "HK$", "$"), ("TWD", "$", "$"), ("KRW", "\u{ffe6}", "\u{20a9}"), ("SGD", "SGD", "$"), ("SEK", "SEK", "kr"), ("NOK", "NOK", "kr"), ("DKK", "DKK", "kr"), ("PLN", "PLN", "z\u{142}"), ("CZK", "CZK", "K\u{10d}"), ("HUF", "HUF", "Ft"), ("RUB", "RUB", "\u{20bd}"), ("BRL", "R$", "R$"), ("MXN", "MX$", "$"), ("ZAR", "ZAR", "R"), ("TRY", "TRY", "\u{20ba}"), ("ILS", "\u{20aa}", "\u{20aa}"), ("THB", "THB", "\u{e3f}"), ("IDR", "IDR", "Rp")],
    names: &[("USD", ["\u{7f8e}\u{5143}", "\u{7f8e}\u{5143}", "\u{7f8e}\u{5143}"]), ("EUR", ["\u{6b50}\u{5143}", "\u{6b50}\u{5143}", "\u{6b50}\u{5143}"]), ("JPY", ["\u{65e5}\u{5713}", "\u{65e5}\u{5713}", "\u{65e5}\u{5713}"]), ("GBP", ["\u{82f1}\u{938a}", "\u{82f1}\u{938a}", "\u{82f1}\u{938a}"]), ("CNY", ["\u{4eba}\u{6c11}\u{5e63}", "\u{4eba}\u{6c11}\u{5e63}", "\u{4eba}\u{6c11}\u{5e63}"]), ("INR", ["\u{5370}\u{5ea6}\u{76e7}\u{6bd4}", "\u{5370}\u{5ea6}\u{76e7}\u{6bd4}", "\u{5370}\u{5ea6}\u{76e7}\u{6bd4}"]), ("CHF", ["\u{745e}\u{58eb}\u{6cd5}\u{90ce}", "\u{745e}\u{58eb}\u{6cd5}\u{90ce}", "\u{745e}\u{58eb}\u{6cd5}\u{90ce}"]), ("CAD", ["\u{52a0}\u{5e63}", "\u{52a0}\u{5e63}", "\u{52a0}\u{5e63}"]), ("AUD", ["\u{6fb3}\u{5e63}", "\u{6fb3}\u{5e63}", "\u{6fb3}\u{5e63}"]), ("NZD", ["\u{7d10}\u{897f}\u{862d}\u{5e63}", "\u{7d10}\u{897f}\u{862d}\u{5e63}", "\u{7d10}\u{897f}\u{862d}\u{5e63}"]), ("HKD", ["\u{6e2f}\u{5e63}", "\u{6e2f}\u{5e63}", "\u{6e2f}\u{5e63}"]), ("TWD", ["\u{65b0}\u{53f0}\u{5e63}", "\u{65b0}\u{53f0}\u{5e63}", "\u{65b0}\u{53f0}\u{5e63}"]), ("KRW", ["\u{97d3}\u{5143}", "\u{97d3}\u{5143}", "\u{97d3}\u{5143}"]), ("SGD", ["\u{65b0}\u{52a0}\u{5761}\u{5e63}", "\u{65b0}\u{52a0}\u{5761}\u{5e63}", "\u{65b0}\u{52a0}\u{5761}\u{5e63}"]), ("SEK", ["\u{745e}\u{5178}\u{514b}\u{6717}", "\u{745e}\u{5178}\u{514b}\u{6717}", "\u{745e}\u{5178}\u{514b}\u{6717}"]), ("NOK", ["\u{632a}\u{5a01}\u{514b}\u{6717}", "\u{632a}\u{5a01}\u{514b}\u{6717}", "\u{632a}\u{5a01}\u{514b}\u{6717}"]), ("DKK", ["\u{4e39}\u{9ea5}\u{514b}\u{6717}", "\u{4e39}\u{9ea5}\u{514b}\u{6717}", "\u{4e39}\u{9ea5}\u{514b}\u{6717}"]), ("PLN", ["\u{6ce2}\u{862d}\u{8332}\u{7f85}\u{63d0}", "\u{6ce2}\u{862d}\u{8332}\u{7f85}\u{63d0}", "\u{6ce2}\u{862d}\u{8332}\u{7f85}\u{63d0}"]), ("CZK", ["\u{6377}\u{514b}\u{514b}\u{6717}", "\u{6377}\u{514b}\u{514b}\u{6717}", "\u{6377}\u{514b}\u{514b}\u{6717}"]), ("HUF", ["\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}", "\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}", "\u{5308}\u{7259}\u{5229}\u{798f}\u{6797}"]), ("RUB", ["\u{4fc4}\u{7f85}\u{65af}\u{76e7}\u{5e03}", "\u{4fc4}\u{7f85}\u{65af}\u{76e7}\u{5e03}", "\u{4fc4}\u{7f85}\u{65af}\u{76e7}\u{5e03}"]), ("BRL", ["\u{5df4}\u{897f}\u{96f7}\u{4e9e}\u{723e}", "\u{5df4}\u{897f}\u{96f7}\u{4e9e}\u{723e}", "\u{5df4}\u{897f}\u{96f7}\u{4e9e}\u{723e}"]), ("MXN", ["\u{58a8}\u{897f}\u{54e5}\u{62ab}\u{7d22}", "\u{58a8}\u{897f}\u{54e5}\u{62ab}\u{7d22}", "\u{58a8}\u{897f}\u{54e5}\u{62ab}\u{7d22}"]), ("ZAR", ["\u{5357}\u{975e}\u{862d}\u{7279}", "\u{5357}\u{975e}\u{862d}\u{7279}", "\u{5357}\u{975e}\u{862d}\u{7279}"]), ("TRY", ["\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}", "\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}", "\u{571f}\u{8033}\u{5176}\u{91cc}\u{62c9}"]), ("ILS", ["\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8b1d}\u{514b}\u{723e}", "\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8b1d}\u{514b}\u{723e}", "\u{4ee5}\u{8272}\u{5217}\u{65b0}\u{8b1d}\u{514b}\u{723e}"]), ("THB", ["\u{6cf0}\u{9296}", "\u{6cf0}\u{9296}", "\u{6cf0}\u{9296}"]), ("IDR", ["\u{5370}\u{5c3c}\u{76fe}", "\u{5370}\u{5c3c}\u{76fe}", "\u{5370}\u{5c3c}\u{76fe}"]), ("KWD", ["\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7d0d}\u{723e}", "\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7d0d}\u{723e}", "\u{79d1}\u{5a01}\u{7279}\u{7b2c}\u{7d0d}\u{723e}"]), ("BHD", ["\u{5df4}\u{6797}\u{7b2c}\u{7d0d}\u{723e}", "\u{5df4}\u{6797}\u{7b2c}\u{7d0d}\u{723e}", "\u{5df4}\u{6797}\u{7b2c}\u{7d0d}\u{723e}"])],
};

// --- END GENERATED NUMBER DATA ---
