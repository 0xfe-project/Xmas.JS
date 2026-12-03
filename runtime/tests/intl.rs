//! Intl.DateTimeFormat: the global, the options, and the text it renders.
//!
//! The zone rules and the calendar are temporal_rs'; the CLDR patterns are a table in
//! runtime/src/modules/intl/cldr_data.rs. What is under test is the seam between them and the
//! JS class: which options are accepted, which are reported back, and what a locale renders.

use xmas_runtime::testkit::{Harness, text_of};

fn eval(script: &str) -> String {
    let mut h = Harness::with_modules();
    match h.eval(script) {
        Ok(value) => text_of(&value).unwrap_or_default(),
        Err(error) => panic!("{script}\n{error}"),
    }
}

/// The same, but the script is expected to throw; the message is the answer.
fn throws(script: &str) -> String {
    let mut h = Harness::with_modules();
    match h.eval(script) {
        Ok(value) => panic!("expected a throw, got {:?}", text_of(&value)),
        Err(error) => error,
    }
}

#[test]
fn intl_is_a_global_with_a_datetimeformat() {
    let answer = eval(
        r#"JSON.stringify([typeof Intl, typeof Intl.DateTimeFormat,
            Object.prototype.toString.call(new Intl.DateTimeFormat('en'))])"#,
    );
    assert_eq!(
        answer,
        r#"["object","function","[object Intl.DateTimeFormat]"]"#
    );
}

#[test]
fn one_named_field_renders_alone() {
    let answer = eval(
        r#"new Intl.DateTimeFormat('en-US', { weekday: 'long', timeZone: 'UTC' })
            .format(Date.UTC(2024, 2, 15))"#,
    );
    assert_eq!(answer, "Friday");
}

/// The epoch is the instant; the zone is what turns it into a wall clock.
#[test]
fn the_time_zone_decides_the_wall_clock() {
    let answer = eval(
        r#"const at = Date.UTC(2024, 2, 15, 14, 30);
        const f = (zone) => new Intl.DateTimeFormat('en-US',
            { hour: '2-digit', minute: '2-digit', hour12: false, timeZone: zone }).format(at);
        JSON.stringify([f('UTC'), f('Asia/Shanghai'), f('America/New_York')])"#,
    );
    assert_eq!(answer, r#"["14:30","22:30","10:30"]"#);
}

/// A wall clock that has no zone of its own: the caller reads the parts and puts them together.
#[test]
fn format_to_parts_gives_the_fields_back() {
    let answer = eval(
        r#"JSON.stringify(new Intl.DateTimeFormat('sv-SE', {
            year: 'numeric', month: 'numeric', day: 'numeric',
            hour: '2-digit', minute: '2-digit', hour12: false, timeZone: 'Asia/Shanghai',
        }).formatToParts(Date.UTC(2026, 9, 18, 1, 30)))"#,
    );
    assert_eq!(
        answer,
        r#"[{"type":"month","value":"10"},{"type":"literal","value":"/"},{"type":"day","value":"18"},{"type":"literal","value":"/"},{"type":"year","value":"2026"},{"type":"literal","value":" "},{"type":"hour","value":"09"},{"type":"literal","value":":"},{"type":"minute","value":"30"}]"#
    );
}

#[test]
fn a_style_renders_a_whole_date_or_time() {
    let answer = eval(
        r#"JSON.stringify([
            new Intl.DateTimeFormat('en-US', { dateStyle: 'full', timeZone: 'UTC' })
                .format(Date.UTC(2024, 2, 15)),
            new Intl.DateTimeFormat('de-DE', { dateStyle: 'long', timeZone: 'UTC' })
                .format(Date.UTC(2024, 2, 15)),
            new Intl.DateTimeFormat('en-US', { timeStyle: 'short', timeZone: 'UTC' })
                .format(Date.UTC(2024, 2, 15, 14, 30)),
        ])"#,
    );
    assert_eq!(
        answer,
        r#"["Friday, March 15, 2024","15. März 2024","2:30 PM"]"#
    );
}

#[test]
fn a_locale_names_its_own_months_and_days() {
    let answer = eval(
        r#"JSON.stringify([
            new Intl.DateTimeFormat('fr-FR', { weekday: 'long', day: 'numeric', month: 'long',
                timeZone: 'UTC' }).format(Date.UTC(2024, 2, 15)),
            new Intl.DateTimeFormat('ja-JP', { dateStyle: 'full', timeZone: 'UTC' })
                .format(Date.UTC(2024, 2, 15)),
        ])"#,
    );
    assert_eq!(answer, r#"["vendredi 15 mars","2024年3月15日金曜日"]"#);
}

/// No option at all is the locale's own short date and short time.
#[test]
fn no_options_render_the_locale_default() {
    let answer = eval(
        r#"JSON.stringify([
            new Intl.DateTimeFormat('en-US', { timeZone: 'UTC' }).format(Date.UTC(2024, 2, 15, 14, 30, 45)),
            new Intl.DateTimeFormat('en-GB', { timeZone: 'UTC' }).format(Date.UTC(2024, 2, 15, 14, 30, 45)),
        ])"#,
    );
    assert_eq!(
        answer,
        r#"["Mar 15, 2024, 2:30:45 PM","15 Mar 2024, 14:30:45"]"#
    );
}

#[test]
fn resolved_options_report_what_was_asked_for() {
    let answer = eval(
        r#"JSON.stringify(new Intl.DateTimeFormat('sv-SE', { hour12: false, timeZone: 'Asia/Shanghai' })
            .resolvedOptions())"#,
    );
    assert_eq!(
        answer,
        r#"{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"Asia/Shanghai","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","hour12":false,"hourCycle":"h23"}"#
    );
}

/// A zone nothing can resolve is a RangeError, which is what a caller watching for a typo expects.
#[test]
fn an_unknown_time_zone_is_a_range_error() {
    let answer = throws(r#"new Intl.DateTimeFormat('en-US', { timeZone: 'Moon/Base' })"#);
    assert!(answer.contains("RangeError"), "{answer}");
}

#[test]
fn the_zone_list_comes_from_the_compiled_tzdb() {
    let answer = eval(
        r#"const zones = Intl.supportedValuesOf('timeZone');
        JSON.stringify([zones.length > 100, zones.includes('Asia/Shanghai'), zones.includes('America/New_York')])"#,
    );
    assert_eq!(answer, "[true,true,true]");
}

#[test]
fn an_invalid_date_formats_as_text_and_throws_from_parts() {
    let answer = eval(
        r#"JSON.stringify([new Intl.DateTimeFormat('en-US').format(NaN),
            (() => { try { new Intl.DateTimeFormat('en-US').formatToParts(NaN); return 'no throw'; }
                     catch (e) { return e.name; } })()])"#,
    );
    assert_eq!(answer, r#"["Invalid Date","RangeError"]"#);
}

/// A range renders both ends, and marks which end a part came from.
#[test]
fn a_range_renders_both_ends() {
    let answer = eval(
        r#"const f = new Intl.DateTimeFormat('en-US', { year: 'numeric', timeZone: 'UTC' });
        JSON.stringify([f.formatRange(Date.UTC(2020, 0, 1), Date.UTC(2021, 0, 1)),
            f.formatRangeToParts(Date.UTC(2020, 0, 1), Date.UTC(2021, 0, 1))])"#,
    );
    assert_eq!(
        answer,
        r#"["2020 – 2021",[{"type":"year","value":"2020"},{"type":"literal","value":" – ","source":"shared"},{"type":"year","value":"2021","source":"endRange"}]]"#
    );
}

/// The Date methods delegate: the same locale and zone, on a value rather than an instant.
#[test]
fn the_date_methods_use_the_same_formatter() {
    let answer = eval(
        r#"const d = new Date(Date.UTC(2024, 2, 15, 14, 30, 45));
        JSON.stringify([d.toLocaleString('en-US', { timeZone: 'UTC' }),
            d.toLocaleDateString('en-GB', { timeZone: 'UTC' }),
            d.toLocaleTimeString('en-US', { timeZone: 'UTC' })])"#,
    );
    assert_eq!(
        answer,
        r#"["Mar 15, 2024, 2:30:45 PM","15/03/2024","02:30:45 PM"]"#
    );
}

/// A tag that is not a language tag at all is a RangeError; an unknown but well formed one falls
/// back to the default locale.
#[test]
fn a_malformed_locale_throws_and_an_unknown_one_falls_back() {
    let answer = eval(
        r#"const bad = (() => { try { new Intl.DateTimeFormat('en_US'); return 'no throw'; }
                              catch (e) { return e.name; } })();
        JSON.stringify([bad, new Intl.DateTimeFormat('xx-YY').resolvedOptions().locale])"#,
    );
    assert_eq!(answer, r#"["RangeError","xx-YY"]"#);
}

// --- Intl.NumberFormat ----------------------------------------------------------------------
//
// The expected values below were printed by Node 24 (ICU 78, CLDR 48) running the same
// expression, not written by hand: the point is to render what V8 renders.

/// The six locales the task names, in each style, as Node 22+ renders them.
#[test]
fn six_locales_render_decimal_percent_and_currency_like_node() {
    let answer = eval(
        r#"JSON.stringify((() => { const out = {}; for (const l of ['en-US','de-DE','fr-FR','en-IN','ja-JP','zh-CN']) out[l] = [
            new Intl.NumberFormat(l).format(-1234567.891),
            new Intl.NumberFormat(l, {style:'percent'}).format(0.256),
            new Intl.NumberFormat(l, {style:'currency', currency:'EUR'}).format(1234.5),
            new Intl.NumberFormat(l, {style:'currency', currency:'USD'}).format(-1234567.891),
            new Intl.NumberFormat(l, {style:'currency', currency:'JPY'}).format(1234.5),
            new Intl.NumberFormat(l, {style:'currency', currency:'CNY', currencyDisplay:'name'}).format(2)]; return out; })())"#,
    );
    assert_eq!(
        answer,
        "{\"en-US\":[\"-1,234,567.891\",\"26%\",\"\u{20ac}1,234.50\",\"-$1,234,567.89\",\"\u{a5}1,235\",\"2.00 Chinese yuan\"],\"de-DE\":[\"-1.234.567,891\",\"26\u{a0}%\",\"1.234,50\u{a0}\u{20ac}\",\"-1.234.567,89\u{a0}$\",\"1.235\u{a0}\u{a5}\",\"2,00 Renminbi Yuan\"],\"fr-FR\":[\"-1\u{202f}234\u{202f}567,891\",\"26\u{a0}%\",\"1\u{202f}234,50\u{a0}\u{20ac}\",\"-1\u{202f}234\u{202f}567,89\u{a0}$US\",\"1\u{202f}235\u{a0}JPY\",\"2,00 yuans renminbi chinois\"],\"en-IN\":[\"-12,34,567.891\",\"26%\",\"\u{20ac}1,234.50\",\"-$12,34,567.89\",\"JP\u{a5}1,235\",\"2.00 Chinese yuan\"],\"ja-JP\":[\"-1,234,567.891\",\"26%\",\"\u{20ac}1,234.50\",\"-$1,234,567.89\",\"\u{ffe5}1,235\",\"2.00\u{4e2d}\u{56fd}\u{4eba}\u{6c11}\u{5143}\"],\"zh-CN\":[\"-1,234,567.891\",\"26%\",\"\u{20ac}1,234.50\",\"-US$1,234,567.89\",\"JP\u{a5}1,235\",\"2.00\u{4eba}\u{6c11}\u{5e01}\"]}"
    );
}

/// minimumIntegerDigits, the fraction and significant digit bounds.
#[test]
fn digit_options() {
    let answer = eval(
        r#"JSON.stringify([[{minimumIntegerDigits:3},5], [{minimumFractionDigits:2},1.5], [{maximumFractionDigits:1},1.25], [{minimumSignificantDigits:4},1.5], [{maximumSignificantDigits:2},1234], [{maximumSignificantDigits:2, maximumFractionDigits:3, roundingPriority:'morePrecision'},1.23456], [{maximumSignificantDigits:2, maximumFractionDigits:3, roundingPriority:'lessPrecision'},1.23456], [{minimumFractionDigits:2,maximumFractionDigits:2,roundingIncrement:5},1.23], [{trailingZeroDisplay:'stripIfInteger',minimumFractionDigits:2},5], [{trailingZeroDisplay:'stripIfInteger',minimumFractionDigits:2},5.1]].map(([o, v]) => new Intl.NumberFormat('en-US', o).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"005\",\"1.50\",\"1.3\",\"1.500\",\"1,200\",\"1.235\",\"1.2\",\"1.25\",\"5\",\"5.10\"]"
    );
}

/// Each of the nine rounding modes, on a value where it decides.
#[test]
fn every_rounding_mode() {
    let answer = eval(
        r#"JSON.stringify([['ceil',-1.5],['floor',-1.5],['expand',1.1],['trunc',-1.9],['halfCeil',-1.5],['halfFloor',1.5],['halfTrunc',1.5],['halfEven',2.5],['halfEven',3.5],['halfExpand',-2.5]].map(([roundingMode, v]) => new Intl.NumberFormat('en-US', {maximumFractionDigits:0, roundingMode}).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"-1\",\"-2\",\"2\",\"-1\",\"-1\",\"1\",\"1\",\"2\",\"4\",\"-3\"]"
    );
}

/// useGrouping: false, true, always, auto and min2; es groups a four-digit number only when told to.
#[test]
fn grouping_options() {
    let answer = eval(
        r#"JSON.stringify([[{useGrouping:false},1234567,'en-US'], [{useGrouping:true},1234,'es-ES'], [{useGrouping:'always'},1234,'es-ES'], [{useGrouping:'auto'},1234,'es-ES'], [{useGrouping:'auto'},12345,'es-ES'], [{useGrouping:'min2'},1234,'en-US'], [{useGrouping:'min2'},12345,'en-US'], [{useGrouping:'true'},1234,'es-ES']].map(([o, v, l]) => [new Intl.NumberFormat(l, o).format(v), new Intl.NumberFormat(l, o).resolvedOptions().useGrouping]))"#,
    );
    assert_eq!(
        answer,
        "[[\"1234567\",false],[\"1.234\",\"always\"],[\"1.234\",\"always\"],[\"1234\",\"auto\"],[\"12.345\",\"auto\"],[\"1234\",\"min2\"],[\"12,345\",\"min2\"],[\"1234\",\"auto\"]]"
    );
}

/// signDisplay, including what it does to zero and negative zero.
#[test]
fn sign_display() {
    let answer = eval(
        r#"JSON.stringify([['always',5], ['always',-0], ['never',-5], ['exceptZero',0], ['exceptZero',-0.0001], ['exceptZero',5], ['negative',-0], ['negative',-5], ['auto',-0]].map(([signDisplay, v]) => new Intl.NumberFormat('en-US', {signDisplay, maximumFractionDigits: 2}).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"+5\",\"-0\",\"5\",\"0\",\"0\",\"+5\",\"0\",\"-5\",\"-0\"]"
    );
}

/// currencyDisplay symbol, narrowSymbol, code and name, and the accounting sign.
#[test]
fn currency_display_and_sign() {
    let answer = eval(
        r#"JSON.stringify([[{currency:'USD',currencySign:'accounting'},-5,'en-US'], [{currency:'EUR',currencySign:'accounting'},-5,'fr-FR'], [{currency:'EUR',currencySign:'accounting'},-5,'de-DE'], [{currency:'EUR',currencyDisplay:'code'},5,'en-US'], [{currency:'EUR',currencyDisplay:'code'},5,'de-DE'], [{currency:'CAD',currencyDisplay:'narrowSymbol'},5,'en-US'], [{currency:'CAD'},5,'en-US'], [{currency:'USD',currencyDisplay:'name'},1,'en-US'], [{currency:'USD',currencyDisplay:'name'},1,'fr-FR'], [{currency:'JPY',currencyDisplay:'name'},1,'ja-JP'], [{currency:'XYZ'},5,'en-US']].map(([o, v, l]) => new Intl.NumberFormat(l, Object.assign({style:'currency'}, o)).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"($5.00)\",\"(5,00\u{a0}\u{20ac})\",\"-5,00\u{a0}\u{20ac}\",\"EUR\u{a0}5.00\",\"5,00\u{a0}EUR\",\"$5.00\",\"CA$5.00\",\"1.00 US dollars\",\"1,00 dollar des \u{c9}tats-Unis\",\"1\u{5186}\",\"XYZ\u{a0}5.00\"]"
    );
}

/// JPY has no minor unit, KWD and BHD three, everything else here two.
#[test]
fn currency_digits_follow_the_currency() {
    let answer = eval(
        r#"JSON.stringify([['JPY',1.5],['KWD',1],['BHD',1.2345],['USD',1],['EUR',0.005]].map(([currency, v]) => new Intl.NumberFormat('en-US', {style:'currency', currency}).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"\u{a5}2\",\"KWD\u{a0}1.000\",\"BHD\u{a0}1.235\",\"$1.00\",\"\u{20ac}0.01\"]"
    );
}

/// The rounding boundaries a binary float gets wrong: 1.005 is 1.01, as in V8.
#[test]
fn rounding_is_decimal_not_binary() {
    let answer = eval(
        r#"JSON.stringify([[{maximumFractionDigits:2},1.005], [{maximumFractionDigits:2},0.125], [{maximumFractionDigits:2},-0.125], [{maximumFractionDigits:2},1.255], [{maximumFractionDigits:2},999.995], [{maximumSignificantDigits:2},9.99], [{maximumFractionDigits:2},'1.005'], [{maximumFractionDigits:20},'0.10000000000000000000005'], [{maximumFractionDigits:1},0.05], [{maximumFractionDigits:0},0.5], [{maximumFractionDigits:2, roundingMode:'halfEven'},0.125], [{style:'percent'},1.005], [{maximumFractionDigits:2},-0.001]].map(([o, v]) => new Intl.NumberFormat('en-US', o).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"1.01\",\"0.13\",\"-0.13\",\"1.26\",\"1,000\",\"10\",\"1.01\",\"0.1\",\"0.1\",\"1\",\"0.12\",\"101%\",\"-0\"]"
    );
}

/// A BigInt, a string and a double far past 2^53 are all formatted from their exact digits.
#[test]
fn bigints_and_huge_numbers_keep_every_digit() {
    let answer = eval(
        r#"JSON.stringify([[{},123456789012345678901234567890n,'en-US'], [{},-123456789012345678901234567890n,'en-IN'], [{},1e21,'en-US'], [{style:'currency',currency:'USD'},10n**25n,'en-US'], [{},2n**64n,'de-DE'], [{},'12345678901234567890.987654321','en-US'], [{},5e-324,'en-US'], [{maximumSignificantDigits:21},0.1,'en-US'], [{},Number.MAX_VALUE,'en-US']].map(([o, v, l]) => new Intl.NumberFormat(l, o).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"123,456,789,012,345,678,901,234,567,890\",\"-1,23,45,67,89,01,23,45,67,89,01,23,45,67,890\",\"1,000,000,000,000,000,000,000\",\"$10,000,000,000,000,000,000,000,000.00\",\"18.446.744.073.709.551.616\",\"12,345,678,901,234,567,890.988\",\"0\",\"0.1\",\"179,769,313,486,231,570,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000,000\"]"
    );
}

/// NaN, the infinities and negative zero, in each style that shows them.
#[test]
fn nan_infinity_and_negative_zero() {
    let answer = eval(
        r#"JSON.stringify([[{},NaN,'en-US'], [{},Infinity,'en-US'], [{},-Infinity,'en-US'], [{},-0,'en-US'], [{style:'percent'},-0,'en-US'], [{signDisplay:'always'},NaN,'en-US'], [{signDisplay:'always'},Infinity,'en-US'], [{style:'currency',currency:'EUR'},-Infinity,'de-DE'], [{style:'currency',currency:'USD',currencySign:'accounting'},-Infinity,'en-US'], [{style:'currency',currency:'USD',currencyDisplay:'code'},NaN,'en-US'], [{},-Infinity,'sv-SE']].map(([o, v, l]) => new Intl.NumberFormat(l, o).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"NaN\",\"\u{221e}\",\"-\u{221e}\",\"-0\",\"-0%\",\"+NaN\",\"+\u{221e}\",\"-\u{221e}\u{a0}\u{20ac}\",\"($\u{221e})\",\"USDNaN\",\"\u{2212}\u{221e}\"]"
    );
}

/// formatToParts: the type sequence for each kind of value.
#[test]
fn format_to_parts_types() {
    let answer = eval(
        r#"JSON.stringify([new Intl.NumberFormat('en-US',{style:'currency',currency:'USD'}).formatToParts(-1234.5), new Intl.NumberFormat('de-DE',{style:'percent', signDisplay:'always'}).formatToParts(0.5), new Intl.NumberFormat('fr-FR',{style:'currency',currency:'EUR'}).formatToParts(1234567.891), new Intl.NumberFormat('en-US',{style:'currency',currency:'USD',currencySign:'accounting'}).formatToParts(-1), new Intl.NumberFormat('en-US').formatToParts(NaN), new Intl.NumberFormat('en-US').formatToParts(-Infinity), new Intl.NumberFormat('en-US',{style:'currency',currency:'EUR',currencyDisplay:'code'}).formatToParts(1)])"#,
    );
    assert_eq!(
        answer,
        "[[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"currency\",\"value\":\"$\"},{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"group\",\"value\":\",\"},{\"type\":\"integer\",\"value\":\"234\"},{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"50\"}],[{\"type\":\"plusSign\",\"value\":\"+\"},{\"type\":\"integer\",\"value\":\"50\"},{\"type\":\"literal\",\"value\":\"\u{a0}\"},{\"type\":\"percentSign\",\"value\":\"%\"}],[{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"group\",\"value\":\"\u{202f}\"},{\"type\":\"integer\",\"value\":\"234\"},{\"type\":\"group\",\"value\":\"\u{202f}\"},{\"type\":\"integer\",\"value\":\"567\"},{\"type\":\"decimal\",\"value\":\",\"},{\"type\":\"fraction\",\"value\":\"89\"},{\"type\":\"literal\",\"value\":\"\u{a0}\"},{\"type\":\"currency\",\"value\":\"\u{20ac}\"}],[{\"type\":\"literal\",\"value\":\"(\"},{\"type\":\"currency\",\"value\":\"$\"},{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"00\"},{\"type\":\"literal\",\"value\":\")\"}],[{\"type\":\"nan\",\"value\":\"NaN\"}],[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"infinity\",\"value\":\"\u{221e}\"}],[{\"type\":\"currency\",\"value\":\"EUR\"},{\"type\":\"literal\",\"value\":\"\u{a0}\"},{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"00\"}]]"
    );
}

/// The regional variants: de-CH and de-AT, sv, es, es-MX, fr-CA, en-GB, zh-TW.
#[test]
fn regional_separators_and_patterns() {
    let answer = eval(
        r#"JSON.stringify([[{},1234567.891,'de-CH'], [{style:'currency',currency:'CHF'},-1234.5,'de-CH'], [{},1234567.891,'de-AT'], [{style:'currency',currency:'EUR'},1234.5,'de-AT'], [{},1234567.891,'sv-SE'], [{},-5,'sv-SE'], [{},1234.5,'es-ES'], [{style:'currency',currency:'MXN'},1234.5,'es-MX'], [{style:'currency',currency:'CAD'},1234.5,'fr-CA'], [{style:'currency',currency:'GBP'},1234.5,'en-GB'], [{style:'currency',currency:'TWD'},1234.5,'zh-TW'], [{style:'percent'},0.5,'fr-CH']].map(([o, v, l]) => new Intl.NumberFormat(l, o).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"1'234'567.891\",\"CHF-1'234.50\",\"1\u{a0}234\u{a0}567,891\",\"\u{20ac}\u{a0}1.234,50\",\"1\u{a0}234\u{a0}567,891\",\"\u{2212}5\",\"1234,5\",\"$1,234.50\",\"1\u{a0}234,50\u{a0}$\",\"\u{a3}1,234.50\",\"$1,234.50\",\"50%\"]"
    );
}

/// Number.prototype.toLocaleString and BigInt.prototype.toLocaleString go through NumberFormat.
#[test]
fn number_and_bigint_to_locale_string_delegate() {
    let answer = eval(
        r#"JSON.stringify([(1234.5).toLocaleString('de-DE'), (0.256).toLocaleString('en-US',{style:'percent'}), (-0).toLocaleString('en-US'), NaN.toLocaleString('en-US'), (123456789012345678901234567890n).toLocaleString('en-IN'), (-5n).toLocaleString('de-DE',{style:'currency',currency:'EUR'}), (1.005).toLocaleString('en-US', {maximumFractionDigits: 2}), Number.prototype.toLocaleString.length, (() => { try { Number.prototype.toLocaleString.call('5'); return 'no throw'; } catch (e) { return e.name; } })()])"#,
    );
    assert_eq!(
        answer,
        "[\"1.234,5\",\"26%\",\"-0\",\"NaN\",\"1,23,45,67,89,01,23,45,67,89,01,23,45,67,890\",\"-5,00\u{a0}\u{20ac}\",\"1.01\",0,\"TypeError\"]"
    );
}

/// resolvedOptions reports the defaults the style implies, fraction digits before significant ones.
#[test]
fn resolved_options() {
    let answer = eval(
        r#"JSON.stringify([new Intl.NumberFormat('en-US').resolvedOptions(), new Intl.NumberFormat('de-DE', {style:'currency', currency:'eur'}).resolvedOptions(), new Intl.NumberFormat('en-US', {style:'percent', maximumSignificantDigits: 3, roundingPriority: 'morePrecision'}).resolvedOptions(), new Intl.NumberFormat('ja-JP', {style:'currency', currency:'JPY', useGrouping: false, signDisplay: 'exceptZero', roundingMode: 'halfEven'}).resolvedOptions()])"#,
    );
    assert_eq!(
        answer,
        "[{\"locale\":\"en-US\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"useGrouping\":\"auto\",\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"},{\"locale\":\"de-DE\",\"numberingSystem\":\"latn\",\"style\":\"currency\",\"currency\":\"EUR\",\"currencyDisplay\":\"symbol\",\"currencySign\":\"standard\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":2,\"maximumFractionDigits\":2,\"useGrouping\":\"auto\",\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"},{\"locale\":\"en-US\",\"numberingSystem\":\"latn\",\"style\":\"percent\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":3,\"useGrouping\":\"auto\",\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"morePrecision\",\"trailingZeroDisplay\":\"auto\"},{\"locale\":\"ja-JP\",\"numberingSystem\":\"latn\",\"style\":\"currency\",\"currency\":\"JPY\",\"currencyDisplay\":\"symbol\",\"currencySign\":\"standard\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"useGrouping\":false,\"notation\":\"standard\",\"signDisplay\":\"exceptZero\",\"roundingIncrement\":1,\"roundingMode\":\"halfEven\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}]"
    );
}

/// ToIntlMathematicalValue: objects, booleans, strings (exactly, including hex), and out-of-range strings.
#[test]
fn values_are_converted_like_v8() {
    let answer = eval(
        r#"JSON.stringify([{ valueOf() { return 3n; } }, true, null, undefined, [5], '  12  ', '0x1F', '', 'abc', '1e400', '-1e-400', '+.5e1', new Number(7)].map((v) => new Intl.NumberFormat('en-US').format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"3\",\"1\",\"0\",\"NaN\",\"5\",\"12\",\"31\",\"0\",\"NaN\",\"\u{221e}\",\"-0\",\"5\",\"7\"]"
    );
}

/// format is a bound getter, the constructor works without new, and supportedLocalesOf answers.
#[test]
fn the_api_surface() {
    let answer = eval(
        r#"JSON.stringify((() => { const f = new Intl.NumberFormat('en-US'); return [f.format === f.format, [1, 2.5, 1000].map(f.format), Intl.NumberFormat('de-DE').format(1234.5), Intl.NumberFormat.length, Object.prototype.toString.call(f), Intl.NumberFormat.supportedLocalesOf(['en-US', 'de-DE'])]; })())"#,
    );
    assert_eq!(
        answer,
        "[true,[\"1\",\"2.5\",\"1,000\"],\"1.234,5\",0,\"[object Intl.NumberFormat]\",[\"en-US\",\"de-DE\"]]"
    );
}

/// What this runtime does not implement throws instead of rendering something else.
#[test]
fn unsupported_options_are_range_errors() {
    let answer = eval(
        r#"JSON.stringify([{style:'unit', unit:'meter'}, {style:'unit'}, {style:'currency'}, {style:'currency', currency:'US'},
            {minimumFractionDigits:3, maximumFractionDigits:1}, {maximumSignificantDigits:22},
            {roundingIncrement:3}, {roundingIncrement:5, maximumSignificantDigits:2}, {roundingMode:'up'},
            {useGrouping:'x'}, {signDisplay:'x'}, {style:'x'}].map((o) => {
                try { new Intl.NumberFormat('en-US', o); return 'no throw'; }
                catch (e) { return e.name; } }))"#,
    );
    assert_eq!(
        answer,
        r#"["RangeError","TypeError","TypeError","RangeError","RangeError","RangeError","RangeError","TypeError","RangeError","RangeError","RangeError","RangeError"]"#
    );
}

/// A locale outside the table falls back the way DateTimeFormat's does: the language, then en-US.
#[test]
fn a_locale_outside_the_table_falls_back() {
    let answer = eval(
        r#"JSON.stringify([new Intl.NumberFormat('xx-YY').format(1234.5),
            new Intl.NumberFormat('de-LU').format(1234.5),
            new Intl.NumberFormat('fr-BE').format(1234.5),
            new Intl.NumberFormat('pt-BR').resolvedOptions().locale])"#,
    );
    assert_eq!(
        answer,
        "[\"1,234.5\",\"1.234,5\",\"1\u{202f}234,5\",\"pt-BR\"]"
    );
}

/// The release smoke test, kept here too.
#[test]
fn euro_in_germany() {
    let answer = eval(
        r#"new Intl.NumberFormat('de-DE', { style: 'currency', currency: 'EUR' }).format(1234.5)"#,
    );
    assert_eq!(answer, "1.234,50\u{a0}\u{20ac}");
}

/// Compact notation, short and long, in the six locales the task names, on the values it names.
#[test]
fn compact_short_and_long_in_six_locales_like_node() {
    let answer = eval(
        r#"JSON.stringify((() => { const out = {}; for (const l of ['en-US','de-DE','fr-FR','ja-JP','zh-CN','en-IN']) for (const d of ['short','long']) { const nf = new Intl.NumberFormat(l, {notation:'compact', compactDisplay:d}); out[l + ' ' + d] = [0, 999, 1000, 12345, 1.5e6, -12345, 1e12].map((v) => nf.format(v)); } return out; })())"#,
    );
    assert_eq!(
        answer,
        "{\"en-US short\":[\"0\",\"999\",\"1K\",\"12K\",\"1.5M\",\"-12K\",\"1T\"],\"en-US long\":[\"0\",\"999\",\"1 thousand\",\"12 thousand\",\"1.5 million\",\"-12 thousand\",\"1 trillion\"],\"de-DE short\":[\"0\",\"999\",\"1000\",\"12.345\",\"1,5\u{a0}Mio.\",\"-12.345\",\"1\u{a0}Bio.\"],\"de-DE long\":[\"0\",\"999\",\"1 Tausend\",\"12 Tausend\",\"1,5 Millionen\",\"-12 Tausend\",\"1 Billion\"],\"fr-FR short\":[\"0\",\"999\",\"1\u{a0}k\",\"12\u{a0}k\",\"1,5\u{a0}M\",\"-12\u{a0}k\",\"1\u{a0}Bn\"],\"fr-FR long\":[\"0\",\"999\",\"mille\",\"12 mille\",\"1,5 million\",\"-12 mille\",\"1 billion\"],\"ja-JP short\":[\"0\",\"999\",\"1000\",\"1.2\u{4e07}\",\"150\u{4e07}\",\"-1.2\u{4e07}\",\"1\u{5146}\"],\"ja-JP long\":[\"0\",\"999\",\"1000\",\"1.2\u{4e07}\",\"150\u{4e07}\",\"-1.2\u{4e07}\",\"1\u{5146}\"],\"zh-CN short\":[\"0\",\"999\",\"1000\",\"1.2\u{4e07}\",\"150\u{4e07}\",\"-1.2\u{4e07}\",\"1\u{4e07}\u{4ebf}\"],\"zh-CN long\":[\"0\",\"999\",\"1000\",\"1.2\u{4e07}\",\"150\u{4e07}\",\"-1.2\u{4e07}\",\"1\u{4e07}\u{4ebf}\"],\"en-IN short\":[\"0\",\"999\",\"1K\",\"12K\",\"15L\",\"-12K\",\"1LCr\"],\"en-IN long\":[\"0\",\"999\",\"1 thousand\",\"12 thousand\",\"15\u{202f}lakh\",\"-12 thousand\",\"1\u{202f}lakh\u{202f}crore\"]}"
    );
}

/// The compact default rounding, the carry into the next magnitude, and digit options that replace it.
#[test]
fn compact_rounds_to_two_significant_digits_or_a_whole_number() {
    let answer = eval(
        r#"JSON.stringify([[{},1234],[{},1250],[{},9999],[{},99999],[{},999950],[{},999999],[{},1050],[{},0.5],[{},-0.001],[{},123456789],[{maximumFractionDigits:2},1234],[{minimumSignificantDigits:3},1234567],[{maximumSignificantDigits:1},1500],[{signDisplay:'always'},12345],[{roundingMode:'floor'},1999]].map(([o, v]) => new Intl.NumberFormat('en-US', Object.assign({notation:'compact'}, o)).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"1.2K\",\"1.3K\",\"10K\",\"100K\",\"1M\",\"1M\",\"1.1K\",\"0.5\",\"-0.001\",\"123M\",\"1.23K\",\"1.234567M\",\"2K\",\"+12K\",\"1.9K\"]"
    );
}

/// The plural form picks the pattern (fr "mille", "millier", "millions"), and a value past the last row keeps its last row.
#[test]
fn compact_patterns_by_plural_and_past_the_last_row() {
    let answer = eval(
        r#"JSON.stringify([['fr-FR',1000],['fr-FR',1100],['fr-FR',2000],['fr-FR',1e6],['fr-FR',2e6],['fr-FR',1e30],['es-ES',1.5e6],['de-DE',1e6],['de-DE',2e9],['en-US',1e21],['sv-SE',1e6],['zh-TW',12345],['en-GB',1e15]].map(([l, v]) => new Intl.NumberFormat(l, {notation:'compact', compactDisplay:'long'}).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"mille\",\"1,1 millier\",\"2 mille\",\"1 million\",\"2 millions\",\"1\u{202f}000\u{202f}000\u{202f}000\u{202f}000\u{202f}000\u{202f}000 billion\",\"1,5 millones\",\"1 Million\",\"2 Milliarden\",\"1,000,000,000 trillion\",\"1 miljon\",\"1.2\u{842c}\",\"1000 trillion\"]"
    );
}

/// A compact currency is always short; its name takes the plural of the whole value; percent is a unit.
#[test]
fn compact_currency_and_percent() {
    let answer = eval(
        r#"JSON.stringify([['en-US',{style:'currency',currency:'USD'},1234567],['en-US',{style:'currency',currency:'USD',compactDisplay:'long'},1234567],['de-DE',{style:'currency',currency:'EUR'},12345678],['ja-JP',{style:'currency',currency:'JPY'},123456],['fr-FR',{style:'currency',currency:'EUR',currencyDisplay:'name'},1234],['es-ES',{style:'currency',currency:'EUR',currencyDisplay:'name'},1000],['en-US',{style:'currency',currency:'EUR',currencyDisplay:'code'},1234],['de-DE',{style:'percent'},1234],['de-CH',{style:'percent'},0.5],['en-US',{style:'percent'},1234]].map(([l, o, v]) => new Intl.NumberFormat(l, Object.assign({notation:'compact'}, o)).format(v)))"#,
    );
    assert_eq!(
        answer,
        "[\"$1.2M\",\"$1.2M\",\"12\u{a0}Mio.\u{a0}\u{20ac}\",\"\u{ffe5}12\u{4e07}\",\"1,2\u{a0}k euros\",\"1\u{a0}mil euros\",\"EUR\u{a0}1.2K\",\"123.400 %\",\"50 %\",\"123K%\"]"
    );
}

/// formatToParts gives the compact text its own part, and resolvedOptions reports the notation.
#[test]
fn compact_parts_and_resolved_options() {
    let answer = eval(
        r#"JSON.stringify([new Intl.NumberFormat('en-US',{notation:'compact'}).formatToParts(-12345), new Intl.NumberFormat('fr-FR',{notation:'compact',compactDisplay:'long'}).formatToParts(1000), new Intl.NumberFormat('en-US',{notation:'compact',style:'percent'}).formatToParts(12.3), new Intl.NumberFormat('en-US',{notation:'compact'}).resolvedOptions(), new Intl.NumberFormat('en-US',{notation:'compact', compactDisplay:'long', maximumFractionDigits:1}).resolvedOptions(), (1234567n).toLocaleString('zh-CN',{notation:'compact'}), (12345).toLocaleString('ja-JP',{notation:'compact'})])"#,
    );
    assert_eq!(
        answer,
        "[[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"12\"},{\"type\":\"compact\",\"value\":\"K\"}],[{\"type\":\"compact\",\"value\":\"mille\"}],[{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"2\"},{\"type\":\"compact\",\"value\":\"K\"},{\"type\":\"unit\",\"value\":\"%\"}],{\"locale\":\"en-US\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":2,\"useGrouping\":\"min2\",\"notation\":\"compact\",\"compactDisplay\":\"short\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"morePrecision\",\"trailingZeroDisplay\":\"auto\"},{\"locale\":\"en-US\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":1,\"useGrouping\":\"min2\",\"notation\":\"compact\",\"compactDisplay\":\"long\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"},\"123\u{4e07}\",\"1.2\u{4e07}\"]"
    );
}

/// Scientific and engineering notation: the mantissa, the exponent parts, and the separator of each locale.
#[test]
fn scientific_and_engineering() {
    let answer = eval(
        r#"JSON.stringify([[{notation:'scientific'},'en-US',12345],[{notation:'scientific'},'en-US',-0.00012345],[{notation:'scientific'},'en-US',0],[{notation:'scientific'},'en-US',999999],[{notation:'engineering'},'en-US',12345],[{notation:'engineering'},'en-US',0.00012345],[{notation:'engineering'},'de-DE',1.5e21],[{notation:'scientific'},'sv-SE',12345],[{notation:'scientific',style:'percent'},'fr-FR',12.34],[{notation:'scientific',maximumFractionDigits:1},'en-US',98765]].map(([o, l, v]) => new Intl.NumberFormat(l, o).format(v)).concat([new Intl.NumberFormat('en-US',{notation:'scientific'}).formatToParts(-0.00012)]))"#,
    );
    assert_eq!(
        answer,
        "[\"1.235E4\",\"-1.235E-4\",\"0E0\",\"1E6\",\"12.345E3\",\"123.45E-6\",\"1,5E21\",\"1,235\u{d7}10^4\",\"1E3\u{a0}%\",\"9.9E4\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"2\"},{\"type\":\"exponentSeparator\",\"value\":\"E\"},{\"type\":\"exponentMinusSign\",\"value\":\"-\"},{\"type\":\"exponentInteger\",\"value\":\"4\"}]]"
    );
}

/// Intl.PluralRules, cardinal, in every language of the table.
#[test]
fn plural_rules_cardinal_like_node() {
    let answer = eval(
        r#"JSON.stringify((() => { const out = {}; for (const l of ['en-US','de-DE','fr-FR','es-ES','sv-SE','ja-JP','zh-CN','en-IN']) { const pr = new Intl.PluralRules(l); out[l] = [0, 1, 2, 1.5, 1.0, 0.5, 1e6, 2e6, 1000001, -1, 21].map((v) => pr.select(v)); } return out; })())"#,
    );
    assert_eq!(
        answer,
        "{\"en-US\":[\"other\",\"one\",\"other\",\"other\",\"one\",\"other\",\"other\",\"other\",\"other\",\"one\",\"other\"],\"de-DE\":[\"other\",\"one\",\"other\",\"other\",\"one\",\"other\",\"other\",\"other\",\"other\",\"one\",\"other\"],\"fr-FR\":[\"one\",\"one\",\"other\",\"one\",\"one\",\"one\",\"many\",\"many\",\"other\",\"one\",\"other\"],\"es-ES\":[\"other\",\"one\",\"other\",\"other\",\"one\",\"other\",\"many\",\"many\",\"other\",\"one\",\"other\"],\"sv-SE\":[\"other\",\"one\",\"other\",\"other\",\"one\",\"other\",\"other\",\"other\",\"other\",\"one\",\"other\"],\"ja-JP\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"zh-CN\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"en-IN\":[\"other\",\"one\",\"other\",\"other\",\"one\",\"other\",\"other\",\"other\",\"other\",\"one\",\"other\"]}"
    );
}

/// Intl.PluralRules, ordinal: 1st 2nd 3rd 4th 11th 21st in English, and the others.
#[test]
fn plural_rules_ordinal_like_node() {
    let answer = eval(
        r#"JSON.stringify((() => { const out = {}; for (const l of ['en-US','de-DE','fr-FR','es-ES','sv-SE','ja-JP','zh-CN','en-IN']) { const pr = new Intl.PluralRules(l, {type:'ordinal'}); out[l] = [0, 1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111, 1.5].map((v) => pr.select(v)); } return out; })())"#,
    );
    assert_eq!(
        answer,
        "{\"en-US\":[\"other\",\"one\",\"two\",\"few\",\"other\",\"other\",\"other\",\"other\",\"one\",\"two\",\"few\",\"one\",\"other\",\"other\"],\"de-DE\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"fr-FR\":[\"other\",\"one\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"es-ES\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"sv-SE\":[\"other\",\"one\",\"one\",\"other\",\"other\",\"other\",\"other\",\"other\",\"one\",\"one\",\"other\",\"one\",\"other\",\"other\"],\"ja-JP\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"zh-CN\":[\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\",\"other\"],\"en-IN\":[\"other\",\"one\",\"two\",\"few\",\"other\",\"other\",\"other\",\"other\",\"one\",\"two\",\"few\",\"one\",\"other\",\"other\"]}"
    );
}

/// Digit options round before the form is chosen; selectRange; resolvedOptions; the class itself.
#[test]
fn plural_rules_options_ranges_and_resolved() {
    let answer = eval(
        r#"JSON.stringify([new Intl.PluralRules('en',{minimumFractionDigits:1}).select(1), new Intl.PluralRules('en',{maximumFractionDigits:0}).select(1.4), new Intl.PluralRules('en',{maximumSignificantDigits:1}).select(1.2), new Intl.PluralRules('fr').selectRange(0, 1), new Intl.PluralRules('fr').selectRange(1, 2), new Intl.PluralRules('en').selectRange(1, 2), new Intl.PluralRules('es').selectRange(1, 1e6), new Intl.PluralRules('en-US').resolvedOptions(), new Intl.PluralRules('fr-CA', {type:'ordinal'}).resolvedOptions(), new Intl.PluralRules(['zh-Hant-TW']).resolvedOptions().locale, Object.prototype.toString.call(new Intl.PluralRules('en')), Intl.PluralRules.length, typeof Intl.PluralRules.supportedLocalesOf, new Intl.PluralRules('en').select(NaN), new Intl.PluralRules('en').select('1')])"#,
    );
    assert_eq!(
        answer,
        "[\"other\",\"one\",\"one\",\"one\",\"other\",\"other\",\"other\",{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"},{\"locale\":\"fr\",\"type\":\"ordinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"},\"zh\",\"[object Intl.PluralRules]\",0,\"function\",\"other\",\"one\"]"
    );
}

// --- Intl.Segmenter ---------------------------------------------------------
//
// Every expected value below is what Node 24.20 printed for the same script.

/// The cases a terminal measures widths with: ZWJ families, flags, skin tones, a decomposed é,
/// Hangul syllables and conjoining jamo, CRLF and an Indic conjunct.
#[test]
fn graphemes_are_extended_grapheme_clusters() {
    let answer = eval(
        r#"const g = new Intl.Segmenter('en', { granularity: 'grapheme' });
        const segs = (s) => [...g.segment(s)].map((x) => x.segment);
        JSON.stringify([segs('👨‍👩‍👧‍👦🇨🇳👍🏽éx'), segs('한국어 각'),
            segs('a\r\nbक्ष'), [...g.segment('🇨🇳x')].map((x) => x.index)])"#,
    );
    assert_eq!(
        answer,
        concat!(
            r#"[["👨‍👩‍👧‍👦","🇨🇳","👍🏽","#,
            "\"e\u{301}\"",
            r#","x"],["한","국","어"," ","#,
            "\"\u{1100}\u{1161}\u{11a8}\"",
            r#"],["a","\r\n","b","क्ष"],[0,4]]"#
        )
    );
}

#[test]
fn words_carry_is_word_like() {
    let answer = eval(
        r#"const w = new Intl.Segmenter('en', { granularity: 'word' });
        JSON.stringify([...w.segment("Hello, world! It's 3.14 now.")]
            .map((x) => [x.segment, x.index, x.isWordLike]))"#,
    );
    assert_eq!(
        answer,
        r#"[["Hello",0,true],[",",5,false],[" ",6,false],["world",7,true],["!",12,false],[" ",13,false],["It's",14,true],[" ",18,false],["3.14",19,true],[" ",23,false],["now",24,true],[".",27,false]]"#
    );
}

/// Korean and kana words match Node. Han runs do not: ICU splits them with a dictionary
/// (Node gives 中文 / 分词 / 测试 and 日本語), and UAX #29's default rules give one ideograph per
/// word. docs/intl.md says so.
#[test]
fn cjk_words_follow_the_default_rules() {
    let answer = eval(
        r#"const w = new Intl.Segmenter('zh', { granularity: 'word' });
        JSON.stringify([...w.segment('中文 日本語のテキスト 한국어 문장')]
            .map((x) => [x.segment, x.isWordLike]))"#,
    );
    assert_eq!(
        answer,
        r#"[["中",true],["文",true],[" ",false],["日",true],["本",true],["語",true],["の",true],["テキスト",true],[" ",false],["한국어",true],[" ",false],["문장",true]]"#
    );
}

#[test]
fn sentences() {
    let answer = eval(
        r#"const s = new Intl.Segmenter('en', { granularity: 'sentence' });
        JSON.stringify([...s.segment('Hello there. How are you? I am fine! Mr. Smith went to Washington. 你好。再见。')]
            .map((x) => x.segment))"#,
    );
    assert_eq!(
        answer,
        r#"["Hello there. ","How are you? ","I am fine! ","Mr. ","Smith went to Washington. ","你好。","再见。"]"#
    );
}

#[test]
fn containing_finds_the_segment_around_an_index() {
    let answer = eval(
        r#"const w = new Intl.Segmenter('en', { granularity: 'word' }).segment('Hello, world!');
        JSON.stringify([w.containing(0), w.containing(5), w.containing(7), w.containing(-1),
            w.containing(99), w.containing(12),
            new Intl.Segmenter('en').segment('👨‍👩‍👧‍👦x').containing(3),
            new Intl.Segmenter('en', { granularity: 'sentence' }).segment('A b. C d.').containing(6)])"#,
    );
    assert_eq!(
        answer,
        r#"[{"segment":"Hello","index":0,"input":"Hello, world!","isWordLike":true},{"segment":",","index":5,"input":"Hello, world!","isWordLike":false},{"segment":"world","index":7,"input":"Hello, world!","isWordLike":true},null,null,{"segment":"!","index":12,"input":"Hello, world!","isWordLike":false},{"segment":"👨‍👩‍👧‍👦","index":0,"input":"👨‍👩‍👧‍👦x"},{"segment":"C d.","index":5,"input":"A b. C d."}]"#
    );
}

#[test]
fn segmenter_options_and_shape() {
    let answer = eval(
        r#"const g = new Intl.Segmenter('en');
        const w = new Intl.Segmenter('en', { granularity: 'word' });
        const out = [g.resolvedOptions(), w.resolvedOptions(),
            new Intl.Segmenter().resolvedOptions().granularity,
            new Intl.Segmenter('zh-CN', { granularity: 'word' }).resolvedOptions(),
            Intl.Segmenter.supportedLocalesOf(['en-US', 'zh']),
            Object.keys([...g.segment('a')][0]), Object.keys([...w.segment('a')][0]),
            Object.prototype.toString.call(g),
            Object.prototype.toString.call(g.segment('a')[Symbol.iterator]()),
            Intl.Segmenter.length];
        try { new Intl.Segmenter('en', { granularity: 'line' }); } catch (e) { out.push(e.name); }
        try { Intl.Segmenter(); } catch (e) { out.push(e.name); }
        JSON.stringify(out)"#,
    );
    assert_eq!(
        answer,
        r#"[{"locale":"en","granularity":"grapheme"},{"locale":"en","granularity":"word"},"grapheme",{"locale":"zh-CN","granularity":"word"},["en-US","zh"],["segment","index","input"],["segment","index","input","isWordLike"],"[object Intl.Segmenter]","[object Segmenter String Iterator]",0,"RangeError","TypeError"]"#
    );
}

/// A long string is cut a window at a time, and the windows agree with Node at every seam.
#[test]
fn a_long_string_iterates_to_the_end() {
    let answer = eval(
        r#"const big = 'Hello wörld 👨‍👩‍👧‍👦 한국어. '.repeat(2000);
        const count = (granularity) => { let n = 0; for (const _ of new Intl.Segmenter('en', { granularity }).segment(big)) n++; return n; };
        JSON.stringify([count('grapheme'), count('word'), count('sentence')])"#,
    );
    assert_eq!(answer, "[38000,18000,2000]");
}
