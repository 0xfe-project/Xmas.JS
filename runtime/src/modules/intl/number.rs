//! Intl.NumberFormat's rendering: exact decimal rounding, grouping, and the CLDR affix patterns.
//!
//! The value arrives as decimal text -- what `String(number)` gives for a Number (the shortest
//! text that round-trips, which is what V8 rounds as well), the digits of a BigInt, or a numeric
//! string as written -- and it is never turned back into a float. Rounding is ECMA-402's
//! ToRawFixed and ToRawPrecision done on the digits, so `1.005` to two places is `1.01` and a
//! 30-digit BigInt keeps all of its digits.
//!
//! The options come resolved from js/intl.js: the JS side has already read, validated and
//! defaulted them, so a value here that is out of its range is a bug there, not a caller error.

use serde_json::Value as Json;

use super::cldr_data::{self, CompactTable, NumberLocale, Ordinal, Plural};

/// A non-negative decimal: `digits × 10^scale`, with no leading or trailing zeros in `digits`.
/// Zero is the empty digit list.
#[derive(Clone, Debug, PartialEq)]
struct Decimal {
    digits: Vec<u8>,
    scale: i64,
}

impl Decimal {
    fn zero() -> Self {
        Decimal {
            digits: Vec::new(),
            scale: 0,
        }
    }

    fn new(mut digits: Vec<u8>, mut scale: i64) -> Self {
        let lead = digits.iter().take_while(|digit| **digit == 0).count();
        digits.drain(..lead);
        while digits.last() == Some(&0) {
            digits.pop();
            scale += 1;
        }
        if digits.is_empty() {
            return Decimal::zero();
        }
        Decimal { digits, scale }
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// The exponent of the leading digit: floor(log10(x)). Meaningless for zero.
    fn magnitude(&self) -> i64 {
        self.digits.len() as i64 - 1 + self.scale
    }
}

/// What a formatted value is before it is rounded.
enum Number {
    NaN,
    Infinity { negative: bool },
    Finite { negative: bool, value: Decimal },
}

/// The shortest decimal text that reads back as the same double -- what V8 rounds from. Rust's
/// float formatting is shortest-round-trip by construction, so this does not depend on the
/// engine's own Number-to-String.
pub(super) fn shortest(number: f64) -> String {
    if number.is_nan() {
        "NaN".to_string()
    } else if number.is_infinite() {
        if number < 0.0 {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_string()
    } else {
        format!("{number:e}")
    }
}

/// Decimal text as the JS side writes it: an optional sign, digits with an optional point, an
/// optional exponent; or NaN and the infinities. Anything else is NaN.
fn parse(text: &str) -> Number {
    let (negative, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if body == "NaN" {
        return Number::NaN;
    }
    if body == "Infinity" {
        return Number::Infinity { negative };
    }
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => match body[at + 1..].parse::<i64>() {
            Ok(exponent) => (&body[..at], exponent),
            // An exponent too long for an i64 is far outside anything a number renders as.
            Err(_) if body[at + 1..].starts_with('-') => (&body[..at], i64::MIN / 4),
            Err(_) => (&body[..at], i64::MAX / 4),
        },
        None => (body, 0),
    };
    let (whole, fraction) = match mantissa.find('.') {
        Some(at) => (&mantissa[..at], &mantissa[at + 1..]),
        None => (mantissa, ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return Number::NaN;
    }
    let mut digits = Vec::with_capacity(whole.len() + fraction.len());
    for byte in whole.bytes().chain(fraction.bytes()) {
        if !byte.is_ascii_digit() {
            return Number::NaN;
        }
        digits.push(byte - b'0');
    }
    let value = Decimal::new(digits, exponent - fraction.len() as i64);
    // ICU holds a decimal of about a thousand digits either side of the point; past that a value
    // is infinite, or nothing at all.
    if !value.is_zero() && value.magnitude() > 999 {
        return Number::Infinity { negative };
    }
    if !value.is_zero() && value.magnitude() < -999 {
        return Number::Finite {
            negative,
            value: Decimal::zero(),
        };
    }
    Number::Finite { negative, value }
}

// --- digit-string integers ------------------------------------------------------------------

/// A non-negative integer as its decimal digits, most significant first; zero is `[0]` or empty.
fn add_small(digits: &mut Vec<u8>, mut carry: u32) {
    for digit in digits.iter_mut().rev() {
        if carry == 0 {
            return;
        }
        let sum = *digit as u32 + carry;
        *digit = (sum % 10) as u8;
        carry = sum / 10;
    }
    while carry > 0 {
        digits.insert(0, (carry % 10) as u8);
        carry /= 10;
    }
}

fn mul_small(digits: &[u8], factor: u32) -> Vec<u8> {
    let mut out = vec![0u8; digits.len()];
    let mut carry = 0u32;
    for (index, digit) in digits.iter().enumerate().rev() {
        let product = *digit as u32 * factor + carry;
        out[index] = (product % 10) as u8;
        carry = product / 10;
    }
    while carry > 0 {
        out.insert(0, (carry % 10) as u8);
        carry /= 10;
    }
    out
}

fn divmod_small(digits: &[u8], divisor: u32) -> (Vec<u8>, u32) {
    let mut quotient = Vec::with_capacity(digits.len());
    let mut remainder = 0u32;
    for digit in digits {
        let current = remainder * 10 + *digit as u32;
        quotient.push((current / divisor) as u8);
        remainder = current % divisor;
    }
    (quotient, remainder)
}

fn strip_leading(mut digits: Vec<u8>) -> Vec<u8> {
    let lead = digits.iter().take_while(|digit| **digit == 0).count();
    digits.drain(..lead);
    digits
}

// --- rounding ---------------------------------------------------------------------------------

/// ECMA-402's unsigned rounding modes: the rounding mode with the sign already folded in.
#[derive(Clone, Copy, PartialEq)]
enum Unsigned {
    Infinity,
    Zero,
    HalfInfinity,
    HalfZero,
    HalfEven,
}

fn unsigned_mode(mode: &str, negative: bool) -> Unsigned {
    match (mode, negative) {
        ("ceil", false) | ("floor", true) | ("expand", _) => Unsigned::Infinity,
        ("ceil", true) | ("floor", false) | ("trunc", _) => Unsigned::Zero,
        ("halfCeil", false) | ("halfFloor", true) => Unsigned::HalfInfinity,
        ("halfCeil", true) | ("halfFloor", false) | ("halfTrunc", _) => Unsigned::HalfZero,
        ("halfEven", _) => Unsigned::HalfEven,
        _ => Unsigned::HalfInfinity,
    }
}

/// Where the dropped part of a value lies against one half of a unit.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Fraction {
    Zero,
    Below,
    Half,
    Above,
}

/// Round `x` to a multiple of `increment × 10^magnitude`: the multiplier, as digits.
fn round_at(x: &Decimal, magnitude: i64, increment: u32, mode: Unsigned) -> Vec<u8> {
    // The digits at or above 10^magnitude, and what is left below them.
    let (kept, dropped): (Vec<u8>, Fraction) = if x.is_zero() {
        (Vec::new(), Fraction::Zero)
    } else {
        let keep = x.magnitude() - magnitude + 1;
        if keep <= 0 {
            // Every digit is below the rounding position; with a gap of zeros, below one half.
            let fraction = if keep < 0 {
                Fraction::Below
            } else {
                classify(&x.digits)
            };
            (Vec::new(), fraction)
        } else if keep as usize >= x.digits.len() {
            let mut kept = x.digits.clone();
            kept.resize(keep as usize, 0);
            (kept, Fraction::Zero)
        } else {
            let (high, low) = x.digits.split_at(keep as usize);
            (high.to_vec(), classify(low))
        }
    };
    let (quotient, remainder) = if increment == 1 {
        (kept, 0)
    } else {
        divmod_small(&kept, increment)
    };
    // Where the value lies between quotient×increment and (quotient+1)×increment, against the half.
    let position = if remainder == 0 && dropped == Fraction::Zero {
        Fraction::Zero
    } else {
        let gap = increment as i64 - 2 * remainder as i64;
        match gap {
            gap if gap >= 2 => Fraction::Below,
            gap if gap <= 0 => {
                if gap == 0 && dropped == Fraction::Zero {
                    Fraction::Half
                } else {
                    Fraction::Above
                }
            }
            _ => match dropped {
                Fraction::Zero | Fraction::Below => Fraction::Below,
                other => other,
            },
        }
    };
    let up = match position {
        Fraction::Zero => false,
        _ => match mode {
            Unsigned::Zero => false,
            Unsigned::Infinity => true,
            Unsigned::HalfZero => position == Fraction::Above,
            Unsigned::HalfInfinity => position >= Fraction::Half,
            Unsigned::HalfEven => match position {
                Fraction::Above => true,
                Fraction::Half => quotient.last().copied().unwrap_or(0) % 2 == 1,
                _ => false,
            },
        },
    };
    let mut quotient = quotient;
    if up {
        add_small(&mut quotient, 1);
    }
    strip_leading(if increment == 1 {
        quotient
    } else {
        mul_small(&quotient, increment)
    })
}

fn classify(low: &[u8]) -> Fraction {
    match low.first() {
        None => Fraction::Zero,
        Some(digit) if *digit < 5 => {
            if low.iter().all(|digit| *digit == 0) {
                Fraction::Zero
            } else {
                Fraction::Below
            }
        }
        Some(digit) if *digit > 5 => Fraction::Above,
        _ => {
            if low[1..].iter().any(|digit| *digit != 0) {
                Fraction::Above
            } else {
                Fraction::Half
            }
        }
    }
}

/// What ToRawFixed and ToRawPrecision return.
struct Raw {
    /// The digits before the point, and after it.
    integer: String,
    fraction: String,
    rounding_magnitude: i64,
    zero: bool,
}

fn digits_text(digits: &[u8]) -> String {
    digits.iter().map(|digit| (b'0' + digit) as char).collect()
}

/// Cut trailing zeros off the fraction, at most `cut` of them.
fn trim_fraction(fraction: &mut String, cut: i64) {
    let mut cut = cut;
    while cut > 0 && fraction.ends_with('0') {
        fraction.pop();
        cut -= 1;
    }
}

fn to_raw_fixed(x: &Decimal, min: i64, max: i64, increment: u32, mode: Unsigned) -> Raw {
    let n = round_at(x, -max, increment, mode);
    let zero = n.is_empty();
    let mut text = if zero {
        "0".to_string()
    } else {
        digits_text(&n)
    };
    let (integer, mut fraction) = if max > 0 {
        let width = max as usize;
        if text.len() <= width {
            text = "0".repeat(width + 1 - text.len()) + &text;
        }
        let at = text.len() - width;
        (text[..at].to_string(), text[at..].to_string())
    } else {
        (text, String::new())
    };
    trim_fraction(&mut fraction, max - min);
    Raw {
        integer,
        fraction,
        rounding_magnitude: -max,
        zero,
    }
}

fn to_raw_precision(x: &Decimal, min: i64, max: i64, mode: Unsigned) -> Raw {
    let p = max;
    let (n, e) = if x.is_zero() {
        (vec![0u8; p as usize], 0)
    } else {
        let mut e = x.magnitude();
        let mut n = round_at(x, e - p + 1, 1, mode);
        if n.len() as i64 > p {
            // 9.99 rounded to two digits is 10: one more digit, so the exponent moves up.
            e += 1;
            n.truncate(p as usize);
        }
        (n, e)
    };
    let text = digits_text(&n);
    let (integer, mut fraction) = if e >= p - 1 {
        (text + &"0".repeat((e - p + 1) as usize), String::new())
    } else if e >= 0 {
        let at = (e + 1) as usize;
        (text[..at].to_string(), text[at..].to_string())
    } else {
        ("0".to_string(), "0".repeat((-(e + 1)) as usize) + &text)
    };
    trim_fraction(&mut fraction, max - min);
    Raw {
        integer,
        fraction,
        rounding_magnitude: e - p + 1,
        zero: x.is_zero() || n.iter().all(|digit| *digit == 0),
    }
}

// --- options ----------------------------------------------------------------------------------

/// The resolved options, as js/intl.js hands them over.
struct Options<'a> {
    locale: &'static NumberLocale,
    style: &'a str,
    currency: &'a str,
    currency_display: &'a str,
    currency_sign: &'a str,
    min_integer: i64,
    min_fraction: i64,
    max_fraction: i64,
    min_significant: i64,
    max_significant: i64,
    rounding_type: &'a str,
    rounding_mode: &'a str,
    rounding_increment: u32,
    trailing_zero: &'a str,
    use_grouping: &'a str,
    sign_display: &'a str,
    notation: &'a str,
    compact_display: &'a str,
}

fn read_options(json: &Json) -> Options<'_> {
    let text = |name: &str, fallback: &'static str| -> &str {
        json.get(name).and_then(Json::as_str).unwrap_or(fallback)
    };
    let number = |name: &str, fallback: i64| -> i64 {
        json.get(name).and_then(Json::as_i64).unwrap_or(fallback)
    };
    Options {
        locale: cldr_data::lookup_number(text("locale", "en-US")),
        style: text("style", "decimal"),
        currency: text("currency", ""),
        currency_display: text("currencyDisplay", "symbol"),
        currency_sign: text("currencySign", "standard"),
        min_integer: number("minimumIntegerDigits", 1),
        min_fraction: number("minimumFractionDigits", 0),
        max_fraction: number("maximumFractionDigits", 3),
        min_significant: number("minimumSignificantDigits", 1),
        max_significant: number("maximumSignificantDigits", 21),
        rounding_type: text("roundingType", "fractionDigits"),
        rounding_mode: text("roundingMode", "halfExpand"),
        rounding_increment: number("roundingIncrement", 1).clamp(1, 5000) as u32,
        trailing_zero: text("trailingZeroDisplay", "auto"),
        // false arrives as the JSON boolean; "always", "auto" and "min2" as text.
        use_grouping: match json.get("useGrouping") {
            Some(Json::String(value)) => value.as_str(),
            Some(Json::Bool(false)) => "false",
            _ => "auto",
        },
        sign_display: text("signDisplay", "auto"),
        notation: text("notation", "standard"),
        compact_display: text("compactDisplay", "short"),
    }
}

// --- formatting -------------------------------------------------------------------------------

pub(super) struct Part {
    pub kind: &'static str,
    pub value: String,
}

/// The digits of a finite value, rounded: the integer part, the fraction, and whether it came
/// out as zero.
fn round(value: &Decimal, negative: bool, options: &Options) -> Raw {
    let mode = unsigned_mode(options.rounding_mode, negative);
    let fixed = || {
        to_raw_fixed(
            value,
            options.min_fraction,
            options.max_fraction,
            options.rounding_increment,
            mode,
        )
    };
    let precision = || {
        to_raw_precision(
            value,
            options.min_significant,
            options.max_significant,
            mode,
        )
    };
    let mut raw = match options.rounding_type {
        "significantDigits" => precision(),
        "morePrecision" | "lessPrecision" => {
            let significant = precision();
            let fixed = fixed();
            let significant_wins = (significant.rounding_magnitude <= fixed.rounding_magnitude)
                == (options.rounding_type == "morePrecision");
            if significant_wins { significant } else { fixed }
        }
        _ => fixed(),
    };
    if options.trailing_zero == "stripIfInteger" && raw.fraction.bytes().all(|b| b == b'0') {
        raw.fraction.clear();
    }
    let width = options.min_integer as usize;
    if raw.integer.len() < width {
        raw.integer = "0".repeat(width - raw.integer.len()) + &raw.integer;
    }
    raw
}

/// The integer digits split into groups by the pattern's sizes, when grouping applies.
fn group(integer: &str, options: &Options, sizes: [u8; 2]) -> Vec<String> {
    let locale = options.locale;
    let min_grouping = match options.use_grouping {
        "false" => return vec![integer.to_string()],
        "always" => 1,
        "min2" => 2,
        _ => locale.min_grouping as usize,
    };
    let primary = sizes[0] as usize;
    let secondary = sizes[1] as usize;
    if integer.len() < primary + min_grouping {
        return vec![integer.to_string()];
    }
    let mut groups = Vec::new();
    let mut end = integer.len();
    groups.push(integer[end - primary..end].to_string());
    end -= primary;
    while end > secondary {
        groups.push(integer[end - secondary..end].to_string());
        end -= secondary;
    }
    groups.push(integer[..end].to_string());
    groups.reverse();
    groups
}

/// The operands CLDR's plural rules read, from the digits as they were rendered.
struct Operands<'a> {
    /// The integer digits, without leading zeros: empty for zero.
    integer: &'a str,
    /// How many fraction digits are visible, and whether they are all zero.
    visible: usize,
    fraction_zero: bool,
}

impl<'a> Operands<'a> {
    fn of(raw: &'a Raw) -> Self {
        // ICU reads the integer operand as a 64-bit value from the last 18 digits, so 10^21
        // counts as 0 there -- and is "un dollar" in French. Matching that matches Node.
        let integer = &raw.integer[raw.integer.len().saturating_sub(18)..];
        Operands {
            integer: integer.trim_start_matches('0'),
            visible: raw.fraction.len(),
            fraction_zero: raw.fraction.bytes().all(|b| b == b'0'),
        }
    }

    /// The integer part modulo 10^width: n % 10 and n % 100 when the value is whole.
    fn last(&self, width: usize) -> u32 {
        let digits = &self.integer[self.integer.len().saturating_sub(width)..];
        digits.parse().unwrap_or(0)
    }
}

/// The cardinal form of a rendered number: "one", "many" or "other". `exponent` is CLDR's
/// compact exponent operand (e): how many zeros a compact pattern took out of the value, which
/// `raw` already has back. es and fr read it: a value written with more than five of them is
/// "many" ("1,2 M euros" picks the name of 1 200 000, with e = 6).
fn cardinal(plural: Plural, raw: &Raw, exponent: i64) -> &'static str {
    let n = Operands::of(raw);
    let millions = n.integer.len() > 6 && n.integer.ends_with("000000");
    let many = (exponent == 0 && millions && n.visible == 0) || exponent > 5;
    match plural {
        Plural::OneIntegerOne if n.integer == "1" && n.visible == 0 => "one",
        Plural::OneSpanish if n.integer == "1" && n.fraction_zero => "one",
        Plural::OneSpanish if many => "many",
        Plural::OneFrench if n.integer.is_empty() || n.integer == "1" => "one",
        Plural::OneFrench if many => "many",
        _ => "other",
    }
}

/// The ordinal form of a rendered number: "one", "two", "few" or "other".
fn ordinal(rule: Ordinal, raw: &Raw) -> &'static str {
    let n = Operands::of(raw);
    // n % 10 is a whole digit only when the value is whole.
    if !n.fraction_zero {
        return "other";
    }
    let (ten, hundred) = (n.last(1), n.last(2));
    match rule {
        Ordinal::English if ten == 1 && hundred != 11 => "one",
        Ordinal::English if ten == 2 && hundred != 12 => "two",
        Ordinal::English if ten == 3 && hundred != 13 => "few",
        Ordinal::Swedish if (ten == 1 || ten == 2) && hundred != 11 && hundred != 12 => "one",
        Ordinal::French if n.integer == "1" => "one",
        _ => "other",
    }
}

/// The plural form a currency name takes after this number: 0 one, 1 many, 2 other.
fn plural_index(plural: Plural, raw: Option<&Raw>, exponent: i64) -> usize {
    match raw.map(|raw| cardinal(plural, raw, exponent)) {
        Some("one") => 0,
        Some("many") => 1,
        _ => 2,
    }
}

fn currency_text(options: &Options, raw: Option<&Raw>, exponent: i64) -> String {
    let code = options.currency;
    let locale = options.locale;
    match options.currency_display {
        "code" => code.to_string(),
        "name" => locale
            .names
            .iter()
            .find(|(name, _)| *name == code)
            .map(|(_, forms)| forms[plural_index(locale.plural, raw, exponent)].to_string())
            .unwrap_or_else(|| code.to_string()),
        display => locale
            .symbols
            .iter()
            .find(|(name, _, _)| *name == code)
            .map(|(_, symbol, narrow)| {
                if display == "narrowSymbol" {
                    narrow.to_string()
                } else {
                    symbol.to_string()
                }
            })
            .unwrap_or_else(|| code.to_string()),
    }
}

/// A currency symbol character in the sense of CLDR's currency spacing: Unicode category S.
fn is_symbol(character: char) -> bool {
    matches!(character,
        '$' | '+' | '<'..='>' | '^' | '`' | '|' | '~' | '\u{a2}'..='\u{a9}' | '\u{ac}' | '\u{ae}'..='\u{b1}'
        | '\u{b4}' | '\u{b8}' | '\u{d7}' | '\u{f7}' | '\u{58f}' | '\u{60b}' | '\u{7fe}'..='\u{7ff}'
        | '\u{9f2}'..='\u{9f3}' | '\u{9fb}' | '\u{af1}' | '\u{bf9}' | '\u{e3f}' | '\u{17db}'
        | '\u{2044}' | '\u{2052}' | '\u{207a}'..='\u{207c}' | '\u{208a}'..='\u{208c}'
        | '\u{20a0}'..='\u{20c0}' | '\u{2100}'..='\u{2bff}' | '\u{a838}' | '\u{fdfc}' | '\u{fe62}'
        | '\u{fe64}'..='\u{fe66}' | '\u{fe69}' | '\u{ff04}' | '\u{ff0b}' | '\u{ff1c}'..='\u{ff1e}'
        | '\u{ffe0}'..='\u{ffe6}' | '\u{ffe8}'..='\u{ffee}')
}

/// Render a whole value into parts. `text` is the value as decimal text; `options` the resolved
/// options as JSON.
pub(super) fn format(text: &str, options: &Json) -> Vec<Part> {
    let options = read_options(options);
    let locale = options.locale;
    let number = parse(text);

    // The rounded digits, the power of ten the notation took out of them, and the sign the
    // pattern is chosen by.
    let (raw, shift, negative, zero, nan) = match &number {
        Number::NaN => (None, 0, false, false, true),
        Number::Infinity { negative } => (None, 0, *negative, false, false),
        Number::Finite { negative, value } => {
            let mut value = value.clone();
            if options.style == "percent" && !value.is_zero() {
                value.scale += 2;
            }
            let (raw, shift) = match options.notation {
                "compact" => {
                    let table = compact_table(&options);
                    scale_and_round(&value, *negative, &options, |magnitude| {
                        i64::from(compact_row(table, magnitude).0)
                    })
                }
                "scientific" => scale_and_round(&value, *negative, &options, |magnitude| magnitude),
                "engineering" => scale_and_round(&value, *negative, &options, |magnitude| {
                    magnitude.div_euclid(3) * 3
                }),
                _ => (round(&value, *negative, &options), 0),
            };
            let zero = raw.zero;
            (Some(raw), shift, *negative, zero, false)
        }
    };
    let exponential = matches!(options.notation, "scientific" | "engineering");

    // 0 positive, 1 negative, 2 positive with an explicit plus sign.
    let pattern_index = match options.sign_display {
        "never" => 0,
        "always" => {
            if negative {
                1
            } else {
                2
            }
        }
        "exceptZero" => {
            if nan || zero {
                0
            } else if negative {
                1
            } else {
                2
            }
        }
        "negative" => {
            if negative && !zero {
                1
            } else {
                0
            }
        }
        _ => {
            if negative {
                1
            } else {
                0
            }
        }
    };

    let (patterns, sizes) = match options.style {
        // Compact percent is ICU's unit pattern for percent, not the percent style's: de
        // "12 %" with a plain space, de-CH and es-MX "12 %" where the style has "12%".
        "percent" if options.notation == "compact" => {
            (&locale.compact_percent_pattern, locale.groups[1])
        }
        "percent" => (&locale.percent_pattern, locale.groups[1]),
        "currency" if options.currency_display == "name" => {
            (&locale.name_pattern, locale.groups[4])
        }
        "currency" if options.currency_sign == "accounting" => {
            (&locale.accounting_pattern, locale.groups[3])
        }
        "currency" => (&locale.currency_pattern, locale.groups[2]),
        _ => (&locale.decimal_pattern, locale.groups[0]),
    };
    let (decimal, group_separator) = if options.style == "currency" {
        (locale.currency_decimal, locale.currency_group)
    } else {
        (locale.decimal, locale.group)
    };
    let pattern = patterns[pattern_index];

    let currency = if options.style == "currency" {
        // A compact name is chosen by the whole value, with the zeros the pattern took out
        // as the e operand: "1,2 k euros", not "1,2 k euro".
        match (&raw, options.notation) {
            (Some(raw), "compact") if shift > 0 => {
                currency_text(&options, Some(&unscaled(raw, shift)), shift)
            }
            _ => currency_text(&options, raw.as_ref(), 0),
        }
    } else {
        String::new()
    };
    let spaced = options.style == "currency" && options.currency_display != "name";

    // The number itself, as parts.
    let mut body: Vec<Part> = Vec::new();
    if nan {
        body.push(Part {
            kind: "nan",
            value: locale.nan.to_string(),
        });
    } else if let Some(raw) = &raw {
        let groups = if exponential {
            vec![raw.integer.clone()]
        } else {
            group(&raw.integer, &options, sizes)
        };
        for (index, group) in groups.into_iter().enumerate() {
            if index > 0 {
                body.push(Part {
                    kind: "group",
                    value: group_separator.to_string(),
                });
            }
            body.push(Part {
                kind: "integer",
                value: group,
            });
        }
        if !raw.fraction.is_empty() {
            body.push(Part {
                kind: "decimal",
                value: decimal.to_string(),
            });
            body.push(Part {
                kind: "fraction",
                value: raw.fraction.clone(),
            });
        }
        if exponential {
            body.push(Part {
                kind: "exponentSeparator",
                value: locale.exponent.to_string(),
            });
            if shift < 0 {
                body.push(Part {
                    kind: "exponentMinusSign",
                    value: locale.minus.to_string(),
                });
            }
            body.push(Part {
                kind: "exponentInteger",
                value: shift.unsigned_abs().to_string(),
            });
        }
    } else {
        body.push(Part {
            kind: "infinity",
            value: locale.infinity.to_string(),
        });
    }
    // Which ends of the number are digits, for the currency spacing: a compact suffix is not.
    let (mut left_digit, mut right_digit) = (raw.is_some(), raw.is_some());
    if let (Some(raw), "compact") = (&raw, options.notation) {
        let template = compact_template(compact_table(&options), locale, raw, shift);
        left_digit = template.starts_with("{n}");
        right_digit = template.ends_with("{n}");
        body = compact_parts(template, body);
    }

    // The template, token by token.
    let mut parts: Vec<Part> = Vec::new();
    let mut previous: Option<&str> = None;
    let mut rest = pattern;
    while !rest.is_empty() {
        let (token, after) = if rest.starts_with('{') && rest.len() >= 3 && &rest[2..3] == "}" {
            (&rest[..3], &rest[3..])
        } else {
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(_, character)| *character == '{')
                .map_or(rest.len(), |(at, _)| at);
            (&rest[..end], &rest[end..])
        };
        match token {
            "{n}" => {
                // Currency spacing: a currency written in letters gets a no-break space against
                // the digits, so "USD 1.00" and "1.00 USD" rather than "USD1.00".
                if spaced
                    && left_digit
                    && previous == Some("{c}")
                    && spaces(currency.chars().last())
                {
                    push_literal(&mut parts, "\u{a0}");
                }
                parts.append(&mut body);
            }
            "{c}" => {
                if spaced
                    && right_digit
                    && previous == Some("{n}")
                    && spaces(currency.chars().next())
                {
                    push_literal(&mut parts, "\u{a0}");
                }
                parts.push(Part {
                    kind: "currency",
                    value: currency.clone(),
                });
            }
            "{-}" => parts.push(Part {
                kind: "minusSign",
                value: locale.minus.to_string(),
            }),
            "{+}" => parts.push(Part {
                kind: "plusSign",
                value: locale.plus.to_string(),
            }),
            "{%}" => parts.push(Part {
                kind: "percentSign",
                value: locale.percent.to_string(),
            }),
            // Compact percent: the sign comes from the unit pattern, and is a unit part.
            "{u}" => parts.push(Part {
                kind: "unit",
                value: locale.percent.to_string(),
            }),
            literal => push_literal(&mut parts, literal),
        }
        previous = Some(token);
        rest = after;
    }
    parts
}

/// A rounded value with `shift` zeros put back on: what a compact pattern divided out.
fn unscaled(raw: &Raw, shift: i64) -> Raw {
    let digits = format!("{}{}", raw.integer, raw.fraction);
    let point = raw.integer.len() + shift.max(0) as usize;
    let digits = format!("{digits:0<point$}");
    Raw {
        integer: digits[..point].to_string(),
        fraction: digits[point..].to_string(),
        rounding_magnitude: raw.rounding_magnitude + shift,
        zero: raw.zero,
    }
}

/// The digits of a rounded value, as a decimal again.
fn decimal_of(raw: &Raw) -> Decimal {
    let digits = raw
        .integer
        .bytes()
        .chain(raw.fraction.bytes())
        .map(|byte| byte - b'0')
        .collect();
    Decimal::new(digits, -(raw.fraction.len() as i64))
}

/// Round a value with a power of ten taken out of it first, the way ICU's
/// chooseMultiplierAndApply does for compact and scientific notation: `power` says how many zeros
/// a value of a magnitude loses. When rounding carries the value into the next magnitude (999.95
/// to 1000) and that magnitude takes out a different power, the rounded value is scaled again
/// and rounded once more, so 999950 is 1M and not 1000K. Returns the rounded digits and the power.
fn scale_and_round(
    value: &Decimal,
    negative: bool,
    options: &Options,
    power: impl Fn(i64) -> i64,
) -> (Raw, i64) {
    if value.is_zero() {
        return (round(value, negative, options), 0);
    }
    let magnitude = value.magnitude();
    let shift = power(magnitude);
    let scaled = Decimal {
        digits: value.digits.clone(),
        scale: value.scale - shift,
    };
    let raw = round(&scaled, negative, options);
    if raw.zero {
        return (raw, shift);
    }
    let rounded = decimal_of(&raw);
    if rounded.magnitude() == magnitude - shift {
        return (raw, shift);
    }
    let next = power(magnitude + 1);
    if next == shift {
        return (raw, shift);
    }
    let rescaled = Decimal {
        scale: rounded.scale - (next - shift),
        ..rounded
    };
    (round(&rescaled, negative, options), next)
}

fn compact_table(options: &Options) -> CompactTable {
    if options.compact_display == "long" && options.style != "currency" {
        options.locale.compact_long
    } else {
        // A currency is always short, as in ICU: there is no long compact currency pattern.
        options.locale.compact_short
    }
}

/// The row of a compact table for a magnitude: a value below one is never compacted, and a
/// value past the last row uses the last row.
fn compact_row(table: CompactTable, magnitude: i64) -> &'static (u8, [&'static str; 4]) {
    let index = magnitude.clamp(0, table.len() as i64 - 1) as usize;
    &table[index]
}

/// The template for a rounded, scaled value: the row by the magnitude the value has after
/// rounding, the form by the plural of the scaled digits (and CLDR's explicit "1" first).
fn compact_template(
    table: CompactTable,
    locale: &NumberLocale,
    raw: &Raw,
    shift: i64,
) -> &'static str {
    let magnitude = if raw.zero {
        0
    } else {
        decimal_of(raw).magnitude() + shift
    };
    let forms = &compact_row(table, magnitude).1;
    let whole = raw.fraction.bytes().all(|b| b == b'0');
    if whole && raw.integer.trim_start_matches('0') == "1" && !forms[3].is_empty() {
        return forms[3];
    }
    let form = match cardinal(locale.plural, raw, 0) {
        "one" => forms[0],
        "many" => forms[1],
        _ => "",
    };
    if form.is_empty() { forms[2] } else { form }
}

/// The parts of a compact template, with the number's own parts in place of {n}.
fn compact_parts(template: &str, mut number: Vec<Part>) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = template;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("{n}") {
            parts.append(&mut number);
            rest = after;
        } else if let Some(after) = rest.strip_prefix('[') {
            let end = after.find(']').unwrap_or(after.len());
            parts.push(Part {
                kind: "compact",
                value: after[..end].to_string(),
            });
            rest = after.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(['{', '[']).unwrap_or(rest.len()).max(1);
            let end = (1..=end)
                .rev()
                .find(|at| rest.is_char_boundary(*at))
                .unwrap_or(end);
            push_literal(&mut parts, &rest[..end]);
            rest = &rest[end..];
        }
    }
    parts
}

/// Whether the end of a currency that touches the digits asks for a space: CLDR's
/// currencySpacing, whose currencyMatch is anything that is neither a symbol nor a separator.
fn spaces(edge: Option<char>) -> bool {
    edge.is_some_and(|character| !is_symbol(character) && !character.is_whitespace())
}

fn push_literal(parts: &mut Vec<Part>, text: &str) {
    match parts.last_mut() {
        Some(last) if last.kind == "literal" => last.value.push_str(text),
        _ => parts.push(Part {
            kind: "literal",
            value: text.to_string(),
        }),
    }
}

/// What Intl.PluralRules.prototype.select answers: the form of a number rounded by the digit
/// options, cardinal or ordinal by the "type" option. NaN and the infinities are "other".
pub(super) fn plural(text: &str, options: &Json) -> &'static str {
    let ordinal_type = options.get("type").and_then(Json::as_str) == Some("ordinal");
    let options = read_options(options);
    match parse(text) {
        Number::Finite { negative, value } => {
            let raw = round(&value, negative, &options);
            if ordinal_type {
                ordinal(options.locale.ordinal, &raw)
            } else {
                cardinal(options.locale.plural, &raw, 0)
            }
        }
        _ => "other",
    }
}

/// The forms a locale's rule can answer, in the order resolvedOptions() lists them.
pub(super) fn plural_categories(locale: &str, ordinal_type: bool) -> &'static [&'static str] {
    let locale = cldr_data::lookup_number(locale);
    if ordinal_type {
        locale.ordinal_categories
    } else {
        locale.cardinal_categories
    }
}

/// The form of a range by the forms of its two ends: CLDR's plural ranges.
pub(super) fn plural_range(locale: &str, start: &str, end: &str) -> &'static str {
    cldr_data::lookup_number(locale)
        .plural_ranges
        .iter()
        .find(|(from, to, _)| *from == start && *to == end)
        .map_or("other", |(_, _, form)| *form)
}

/// The number of fraction digits a currency code is written with.
pub(super) fn currency_digits(code: &str) -> u8 {
    cldr_data::currency_digits(code)
}

/// The currencies the table names, for Intl.supportedValuesOf('currency').
pub(super) fn known_currencies() -> &'static [&'static str] {
    cldr_data::KNOWN_CURRENCIES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(value: &str, options: &str) -> String {
        let json: Json = serde_json::from_str(options).unwrap();
        format(value, &json)
            .into_iter()
            .map(|part| part.value)
            .collect()
    }

    #[test]
    fn rounding_is_decimal() {
        let two = r#"{"locale":"en","maximumFractionDigits":2}"#;
        assert_eq!(render("1.005", two), "1.01");
        assert_eq!(render("0.125", two), "0.13");
        assert_eq!(render("-0.001", two), "-0");
        assert_eq!(render("999.995", two), "1,000");
        assert_eq!(
            render(
                "0.125",
                r#"{"locale":"en","maximumFractionDigits":2,"roundingMode":"halfEven"}"#
            ),
            "0.12"
        );
    }

    #[test]
    fn significant_digits_carry_into_a_new_digit() {
        let options =
            r#"{"locale":"en","roundingType":"significantDigits","maximumSignificantDigits":2}"#;
        assert_eq!(render("9.99", options), "10");
        assert_eq!(render("0.000999", options), "0.001");
        assert_eq!(render("123456", options), "120,000");
    }

    #[test]
    fn indian_grouping() {
        assert_eq!(
            render("1234567.891", r#"{"locale":"en-IN"}"#),
            "12,34,567.891"
        );
    }

    #[test]
    fn increments_round_to_their_multiple() {
        let options = r#"{"locale":"en","minimumFractionDigits":2,"maximumFractionDigits":2,"roundingIncrement":5}"#;
        assert_eq!(render("1.23", options), "1.25");
        assert_eq!(render("1.22", options), "1.20");
    }
}
