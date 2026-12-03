//! Intl.DateTimeFormat against Node, field combination by field combination.
//!
//! Every expectation below is what Node 24 (ICU 77, CLDR 48) prints for the same script: the
//! seven locales the task named, two instants (one with single-digit fields, to show the padding),
//! in UTC. The pattern data itself is scripts/gen-intl-dates.mjs's, which checks every option
//! combination against Node when it runs; these tests pin the seam: the defaults, the option
//! reading, the hour cycle, formatToParts and resolvedOptions.

use xmas_runtime::testkit::{Harness, text_of};

const PRELUDE: &str = r#"const L = ['sv-SE', 'en-US', 'de-DE', 'fr-FR', 'ja-JP', 'zh-CN', 'en-GB'];
const AT = [Date.UTC(2026, 9, 18, 9, 30, 5), Date.UTC(2027, 0, 3, 0, 7, 45)];
const show = (value) => JSON.stringify(value).replace(/\u202f/g, '\\u202f');
const each = (options) => L.map((l) => AT.map((t) => new Intl.DateTimeFormat(l, { timeZone: 'UTC', ...options }).format(t)).join(' | '));"#;

fn eval(script: &str) -> String {
    let mut h = Harness::with_modules();
    let script = format!("{PRELUDE}\nshow({script})");
    match h.eval(&script) {
        Ok(value) => text_of(&value).unwrap_or_default(),
        Err(error) => panic!("{script}\n{error}"),
    }
}

/// No option at all is year, month and day, numeric: no time.
#[test]
fn no_options_is_year_month_day() {
    assert_eq!(
        eval(r#"each({})"#),
        r#"["2026-10-18 | 2027-01-03","10/18/2026 | 1/3/2027","18.10.2026 | 3.1.2027","18/10/2026 | 03/01/2027","2026/10/18 | 2027/1/3","2026/10/18 | 2027/1/3","18/10/2026 | 03/01/2027"]"#
    );
}

/// The case the task started from: sv-SE is "18/10", en-US "10/18".
#[test]
fn month_and_day_two_digit() {
    assert_eq!(
        eval(r#"each({ month: '2-digit', day: '2-digit' })"#),
        r#"["18/10 | 03/01","10/18 | 01/03","18.10. | 03.01.","18/10 | 03/01","10/18 | 01/03","10/18 | 01/03","18/10 | 03/01"]"#
    );
}

#[test]
fn month_and_day_numeric() {
    assert_eq!(
        eval(r#"each({ month: 'numeric', day: 'numeric' })"#),
        r#"["18/10 | 3/1","10/18 | 1/3","18.10. | 3.1.","18/10 | 03/01","10/18 | 1/3","10/18 | 1/3","18/10 | 03/01"]"#
    );
}

#[test]
fn month_numeric_day_two_digit() {
    assert_eq!(
        eval(r#"each({ month: 'numeric', day: '2-digit' })"#),
        r#"["18/10 | 03/1","10/18 | 1/03","18.10. | 03.1.","18/10 | 03/01","10/18 | 1/03","10/18 | 1/03","18/10 | 03/1"]"#
    );
}

#[test]
fn year_and_month_numeric() {
    assert_eq!(
        eval(r#"each({ year: 'numeric', month: 'numeric' })"#),
        r#"["2026-10 | 2027-01","10/2026 | 1/2027","10/2026 | 1/2027","10/2026 | 01/2027","2026/10 | 2027/1","2026/10 | 2027/1","10/2026 | 01/2027"]"#
    );
}

#[test]
fn year_and_month_two_digit() {
    assert_eq!(
        eval(r#"each({ year: 'numeric', month: '2-digit' })"#),
        r#"["2026-10 | 2027-01","10/2026 | 01/2027","10/2026 | 01/2027","10/2026 | 01/2027","2026/10 | 2027/01","2026年10月 | 2027年1月","10/2026 | 01/2027"]"#
    );
}

#[test]
fn year_and_long_month() {
    assert_eq!(
        eval(r#"each({ year: 'numeric', month: 'long' })"#),
        r#"["oktober 2026 | januari 2027","October 2026 | January 2027","Oktober 2026 | Januar 2027","octobre 2026 | janvier 2027","2026年10月 | 2027年1月","2026年10月 | 2027年1月","October 2026 | January 2027"]"#
    );
}

#[test]
fn short_month_and_day() {
    assert_eq!(
        eval(r#"each({ month: 'short', day: 'numeric' })"#),
        r#"["18 okt. | 3 jan.","Oct 18 | Jan 3","18. Okt. | 3. Jan.","18 oct. | 3 janv.","10月18日 | 1月3日","10月18日 | 1月3日","18 Oct | 3 Jan"]"#
    );
}

#[test]
fn long_month_and_day() {
    assert_eq!(
        eval(r#"each({ month: 'long', day: 'numeric' })"#),
        r#"["18 oktober | 3 januari","October 18 | January 3","18. Oktober | 3. Januar","18 octobre | 3 janvier","10月18日 | 1月3日","10月18日 | 1月3日","18 October | 3 January"]"#
    );
}

#[test]
fn weekday_alone() {
    assert_eq!(
        eval(r#"['long', 'short', 'narrow'].map((weekday) => each({ weekday }))"#),
        r#"[["söndag | söndag","Sunday | Sunday","Sonntag | Sonntag","dimanche | dimanche","日曜日 | 日曜日","星期日 | 星期日","Sunday | Sunday"],["sön | sön","Sun | Sun","So | So","dim. | dim.","日 | 日","周日 | 周日","Sun | Sun"],["S | S","S | S","S | S","D | D","日 | 日","日 | 日","S | S"]]"#
    );
}

#[test]
fn month_alone() {
    assert_eq!(
        eval(
            r#"['numeric', '2-digit', 'short', 'long', 'narrow'].map((month) => each({ month }))"#
        ),
        r#"[["10 | 1","10 | 1","10 | 1","10 | 1","10月 | 1月","10月 | 1月","10 | 1"],["10 | 01","10 | 01","10 | 01","10 | 01","10月 | 01月","10月 | 01月","10 | 01"],["okt. | jan.","Oct | Jan","Okt | Jan","oct. | janv.","10月 | 1月","10月 | 1月","Oct | Jan"],["oktober | januari","October | January","Oktober | Januar","octobre | janvier","10月 | 1月","十月 | 一月","October | January"],["O | J","O | J","O | J","O | J","10月 | 1月","10 | 1","O | J"]]"#
    );
}

#[test]
fn day_alone_and_year_alone() {
    assert_eq!(
        eval(r#"[each({ day: '2-digit' }), each({ year: 'numeric' }), each({ year: '2-digit' })]"#),
        r#"[["18 | 03","18 | 03","18 | 03","18 | 03","18日 | 03日","18日 | 03日","18 | 03"],["2026 | 2027","2026 | 2027","2026 | 2027","2026 | 2027","2026年 | 2027年","2026年 | 2027年","2026 | 2027"],["26 | 27","26 | 27","26 | 27","26 | 27","26年 | 27年","26年 | 27年","26 | 27"]]"#
    );
}

#[test]
fn year_month_day_numeric() {
    assert_eq!(
        eval(r#"each({ year: 'numeric', month: 'numeric', day: 'numeric' })"#),
        r#"["2026-10-18 | 2027-01-03","10/18/2026 | 1/3/2027","18.10.2026 | 3.1.2027","18/10/2026 | 03/01/2027","2026/10/18 | 2027/1/3","2026/10/18 | 2027/1/3","18/10/2026 | 03/01/2027"]"#
    );
}

#[test]
fn year_month_day_two_digit() {
    assert_eq!(
        eval(r#"each({ year: 'numeric', month: '2-digit', day: '2-digit' })"#),
        r#"["2026-10-18 | 2027-01-03","10/18/2026 | 01/03/2027","18.10.2026 | 03.01.2027","18/10/2026 | 03/01/2027","2026/10/18 | 2027/01/03","2026/10/18 | 2027/01/03","18/10/2026 | 03/01/2027"]"#
    );
}

#[test]
fn two_digit_year_month_day() {
    assert_eq!(
        eval(r#"each({ year: '2-digit', month: '2-digit', day: '2-digit' })"#),
        r#"["26-10-18 | 27-01-03","10/18/26 | 01/03/27","18.10.26 | 03.01.27","18/10/26 | 03/01/27","26/10/18 | 27/01/03","26/10/18 | 27/01/03","18/10/26 | 03/01/27"]"#
    );
}

#[test]
fn weekday_with_a_full_date() {
    assert_eq!(
        eval(
            r#"[each({ weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' }), each({ weekday: 'short', year: 'numeric', month: 'short', day: 'numeric' }), each({ weekday: 'short', month: 'numeric', day: 'numeric' })]"#
        ),
        r#"[["söndag 18 oktober 2026 | söndag 3 januari 2027","Sunday, October 18, 2026 | Sunday, January 3, 2027","Sonntag, 18. Oktober 2026 | Sonntag, 3. Januar 2027","dimanche 18 octobre 2026 | dimanche 3 janvier 2027","2026年10月18日日曜日 | 2027年1月3日日曜日","2026年10月18日星期日 | 2027年1月3日星期日","Sunday, 18 October 2026 | Sunday, 3 January 2027"],["sön 18 okt. 2026 | sön 3 jan. 2027","Sun, Oct 18, 2026 | Sun, Jan 3, 2027","So., 18. Okt. 2026 | So., 3. Jan. 2027","dim. 18 oct. 2026 | dim. 3 janv. 2027","2026年10月18日(日) | 2027年1月3日(日)","2026年10月18日周日 | 2027年1月3日周日","Sun, 18 Oct 2026 | Sun, 3 Jan 2027"],["sön 18/10 | sön 3/1","Sun, 10/18 | Sun, 1/3","So., 18.10. | So., 3.1.","dim. 18/10 | dim. 03/01","10/18(日) | 1/3(日)","10/18周日 | 1/3周日","Sun 18/10 | Sun 03/01"]]"#
    );
}

#[test]
fn time_alone() {
    assert_eq!(
        eval(
            r#"[each({ hour: 'numeric', minute: 'numeric' }), each({ hour: '2-digit', minute: '2-digit' }), each({ hour: 'numeric', minute: '2-digit', second: '2-digit' }), each({ hour: 'numeric' })]"#
        ),
        r#"[["09:30 | 00:07","9:30 AM | 12:07 AM","09:30 | 00:07","09:30 | 00:07","9:30 | 0:07","09:30 | 00:07","09:30 | 00:07"],["09:30 | 00:07","09:30 AM | 12:07 AM","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07"],["9:30:05 | 0:07:45","9:30:05 AM | 12:07:45 AM","9:30:05 | 0:07:45","9:30:05 | 0:07:45","9:30:05 | 0:07:45","9:30:05 | 0:07:45","9:30:05 | 0:07:45"],["09 | 00","9 AM | 12 AM","09 Uhr | 00 Uhr","09 h | 00 h","9時 | 0時","9时 | 0时","09 | 00"]]"#
    );
}

/// hour12 wins over hourCycle; either wins over the locale.
#[test]
fn the_hour_cycle() {
    assert_eq!(
        eval(
            r#"[each({ hour: '2-digit', minute: '2-digit', hourCycle: 'h23', hour12: false }), each({ hour: 'numeric', minute: '2-digit', hour12: true }), each({ hour: 'numeric', minute: '2-digit', hour12: false }), each({ hour: 'numeric', minute: '2-digit', hourCycle: 'h11' }), each({ hour: 'numeric', minute: '2-digit', hourCycle: 'h24' })]"#
        ),
        r#"[["09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07","09:30 | 00:07"],["9:30 fm | 12:07 fm","9:30 AM | 12:07 AM","9:30 AM | 12:07 AM","9:30 AM | 12:07 AM","午前9:30 | 午前0:07","上午9:30 | 上午12:07","9:30 am | 12:07 am"],["9:30 | 0:07","09:30 | 00:07","9:30 | 0:07","9:30 | 0:07","9:30 | 0:07","9:30 | 0:07","9:30 | 0:07"],["9:30 fm | 0:07 fm","9:30 AM | 0:07 AM","9:30 AM | 0:07 AM","9:30 AM | 0:07 AM","午前9:30 | 午前0:07","上午9:30 | 上午0:07","9:30 am | 0:07 am"],["9:30 | 24:07","09:30 | 24:07","9:30 | 24:07","9:30 | 24:07","9:30 | 24:07","9:30 | 24:07","9:30 | 24:07"]]"#
    );
}

#[test]
fn minute_and_second_alone() {
    assert_eq!(
        eval(
            r#"[each({ minute: '2-digit', second: '2-digit' }), each({ minute: 'numeric' }), each({ second: 'numeric' })]"#
        ),
        r#"[["30:05 | 07:45","30:05 | 07:45","30:05 | 07:45","30:05 | 07:45","30:05 | 07:45","30:05 | 07:45","30:05 | 07:45"],["30 | 7","30 | 7","30 | 7","30 | 7","30 | 7","30 | 7","30 | 7"],["5 | 45","5 | 45","5 | 45","5 | 45","5 | 45","5 | 45","5 | 45"]]"#
    );
}

#[test]
fn date_and_time_together() {
    assert_eq!(
        eval(
            r#"[each({ year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }), each({ month: 'long', day: 'numeric', hour: 'numeric', minute: 'numeric' }), each({ weekday: 'short', hour: 'numeric', minute: '2-digit' }), each({ year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric', hour12: false })]"#
        ),
        r#"[["2026-10-18 09:30 | 2027-01-03 00:07","10/18/2026, 09:30 AM | 01/03/2027, 12:07 AM","18.10.2026, 09:30 | 03.01.2027, 00:07","18/10/2026 09:30 | 03/01/2027 00:07","2026/10/18 09:30 | 2027/01/03 00:07","2026/10/18 09:30 | 2027/01/03 00:07","18/10/2026, 09:30 | 03/01/2027, 00:07"],["18 oktober kl. 09:30 | 3 januari kl. 00:07","October 18 at 9:30 AM | January 3 at 12:07 AM","18. Oktober um 09:30 | 3. Januar um 00:07","18 octobre à 09:30 | 3 janvier à 00:07","10月18日 9:30 | 1月3日 0:07","10月18日 09:30 | 1月3日 00:07","18 October at 09:30 | 3 January at 00:07"],["sön 09:30 | sön 00:07","Sun 9:30 AM | Sun 12:07 AM","So., 09:30 | So., 00:07","dim. 09:30 | dim. 00:07","9:30 (日) | 0:07 (日)","周日09:30 | 周日00:07","Sun 09:30 | Sun 00:07"],["2026-10-18 09:30:05 | 2027-01-03 00:07:45","10/18/2026, 09:30:05 | 1/3/2027, 00:07:45","18.10.2026, 09:30:05 | 3.1.2027, 00:07:45","18/10/2026 09:30:05 | 03/01/2027 00:07:45","2026/10/18 9:30:05 | 2027/1/3 0:07:45","2026/10/18 09:30:05 | 2027/1/3 00:07:45","18/10/2026, 09:30:05 | 03/01/2027, 00:07:45"]]"#
    );
}

/// A zone name is not a field of its own: the default date comes with it.
#[test]
fn a_zone_name_alone_adds_the_date() {
    assert_eq!(
        eval(
            r#"[each({ timeZoneName: 'short' }), each({ hour: 'numeric', timeZoneName: 'shortOffset' })]"#
        ),
        r#"[["2026-10-18 UTC | 2027-01-03 UTC","10/18/2026, UTC | 1/3/2027, UTC","18.10.2026, UTC | 3.1.2027, UTC","18/10/2026 UTC | 03/01/2027 UTC","2026/10/18 UTC | 2027/1/3 UTC","2026/10/18 UTC | 2027/1/3 UTC","18/10/2026, UTC | 03/01/2027, UTC"],["09 GMT+0 | 00 GMT+0","9 AM GMT+0 | 12 AM GMT+0","09 Uhr GMT+0 | 00 Uhr GMT+0","09 h UTC+0 | 00 h UTC+0","9時 GMT+0 | 0時 GMT+0","GMT+09时 | GMT+00时","09 GMT+0 | 00 GMT+0"]]"#
    );
}

/// The offset in the locale’s GMT format: fr writes "UTC", fr and sv a U+2212 minus.
#[test]
fn gmt_offsets() {
    assert_eq!(
        eval(
            r#"['Asia/Kolkata', 'America/New_York', 'Asia/Shanghai'].map((timeZone) => L.map((l) => ['shortOffset', 'longOffset'].map((timeZoneName) => new Intl.DateTimeFormat(l, { timeZone, timeZoneName, hour: 'numeric' }).format(AT[0])).join(' | ')))"#
        ),
        r#"[["15 GMT+5:30 | 15 GMT+05:30","3 PM GMT+5:30 | 3 PM GMT+05:30","15 Uhr GMT+5:30 | 15 Uhr GMT+05:30","15 h UTC+5:30 | 15 h UTC+05:30","15時 GMT+5:30 | 15時 GMT+05:30","GMT+5:3015时 | GMT+05:3015时","15 GMT+5:30 | 15 GMT+05:30"],["05 GMT−4 | 05 GMT−04:00","5 AM GMT-4 | 5 AM GMT-04:00","05 Uhr GMT-4 | 05 Uhr GMT-04:00","05 h UTC−4 | 05 h UTC−04:00","5時 GMT-4 | 5時 GMT-04:00","GMT-45时 | GMT-04:005时","05 GMT-4 | 05 GMT-04:00"],["17 GMT+8 | 17 GMT+08:00","5 PM GMT+8 | 5 PM GMT+08:00","17 Uhr GMT+8 | 17 Uhr GMT+08:00","17 h UTC+8 | 17 h UTC+08:00","17時 GMT+8 | 17時 GMT+08:00","GMT+817时 | GMT+08:0017时","17 GMT+8 | 17 GMT+08:00"]]"#
    );
}

#[test]
fn styles() {
    assert_eq!(
        eval(
            r#"[each({ dateStyle: 'full' }), each({ dateStyle: 'long' }), each({ dateStyle: 'medium' }), each({ dateStyle: 'short' }), each({ timeStyle: 'medium' }), each({ timeStyle: 'short' }), each({ dateStyle: 'medium', timeStyle: 'short' }), each({ dateStyle: 'short', timeStyle: 'medium', hour12: true }), each({ dateStyle: 'long', timeStyle: 'short', hourCycle: 'h23' })]"#
        ),
        r#"[["söndag 18 oktober 2026 | söndag 3 januari 2027","Sunday, October 18, 2026 | Sunday, January 3, 2027","Sonntag, 18. Oktober 2026 | Sonntag, 3. Januar 2027","dimanche 18 octobre 2026 | dimanche 3 janvier 2027","2026年10月18日日曜日 | 2027年1月3日日曜日","2026年10月18日星期日 | 2027年1月3日星期日","Sunday, 18 October 2026 | Sunday, 3 January 2027"],["18 oktober 2026 | 3 januari 2027","October 18, 2026 | January 3, 2027","18. Oktober 2026 | 3. Januar 2027","18 octobre 2026 | 3 janvier 2027","2026年10月18日 | 2027年1月3日","2026年10月18日 | 2027年1月3日","18 October 2026 | 3 January 2027"],["18 okt. 2026 | 3 jan. 2027","Oct 18, 2026 | Jan 3, 2027","18.10.2026 | 03.01.2027","18 oct. 2026 | 3 janv. 2027","2026/10/18 | 2027/01/03","2026年10月18日 | 2027年1月3日","18 Oct 2026 | 3 Jan 2027"],["2026-10-18 | 2027-01-03","10/18/26 | 1/3/27","18.10.26 | 03.01.27","18/10/2026 | 03/01/2027","2026/10/18 | 2027/01/03","2026/10/18 | 2027/1/3","18/10/2026 | 03/01/2027"],["09:30:05 | 00:07:45","9:30:05 AM | 12:07:45 AM","09:30:05 | 00:07:45","09:30:05 | 00:07:45","9:30:05 | 0:07:45","09:30:05 | 00:07:45","09:30:05 | 00:07:45"],["09:30 | 00:07","9:30 AM | 12:07 AM","09:30 | 00:07","09:30 | 00:07","9:30 | 0:07","09:30 | 00:07","09:30 | 00:07"],["18 okt. 2026 09:30 | 3 jan. 2027 00:07","Oct 18, 2026, 9:30 AM | Jan 3, 2027, 12:07 AM","18.10.2026, 09:30 | 03.01.2027, 00:07","18 oct. 2026, 09:30 | 3 janv. 2027, 00:07","2026/10/18 9:30 | 2027/01/03 0:07","2026年10月18日 09:30 | 2027年1月3日 00:07","18 Oct 2026, 09:30 | 3 Jan 2027, 00:07"],["2026-10-18 09:30:05 fm | 2027-01-03 12:07:45 fm","10/18/26, 9:30:05 AM | 1/3/27, 12:07:45 AM","18.10.26, 09:30:05 AM | 03.01.27, 12:07:45 AM","18/10/2026 09:30:05 AM | 03/01/2027 12:07:45 AM","2026/10/18 午前9:30:05 | 2027/01/03 午前0:07:45","2026/10/18 上午09:30:05 | 2027/1/3 上午12:07:45","18/10/2026, 09:30:05 am | 03/01/2027, 12:07:45 am"],["18 oktober 2026 kl. 09:30 | 3 januari 2027 kl. 00:07","October 18, 2026 at 09:30 | January 3, 2027 at 00:07","18. Oktober 2026 um 09:30 | 3. Januar 2027 um 00:07","18 octobre 2026 à 09:30 | 3 janvier 2027 à 00:07","2026年10月18日 9:30 | 2027年1月3日 0:07","2026年10月18日 09:30 | 2027年1月3日 00:07","18 October 2026 at 09:30 | 3 January 2027 at 00:07"]]"#
    );
}

/// U+202F before AM/PM stays in the parts; format() makes it a space, as V8 does.
#[test]
fn format_to_parts() {
    assert_eq!(
        eval(
            r#"L.map((l) => [{}, { month: '2-digit', day: '2-digit' }, { year: 'numeric', month: 'long', day: 'numeric' }, { weekday: 'short', hour: 'numeric', minute: '2-digit' }, { hour: 'numeric', minute: '2-digit', hour12: true }].map((options) => new Intl.DateTimeFormat(l, { timeZone: 'UTC', ...options }).formatToParts(AT[1])))"#
        ),
        r#"[[[{"type":"year","value":"2027"},{"type":"literal","value":"-"},{"type":"month","value":"01"},{"type":"literal","value":"-"},{"type":"day","value":"03"}],[{"type":"day","value":"03"},{"type":"literal","value":"/"},{"type":"month","value":"01"}],[{"type":"day","value":"3"},{"type":"literal","value":" "},{"type":"month","value":"januari"},{"type":"literal","value":" "},{"type":"year","value":"2027"}],[{"type":"weekday","value":"sön"},{"type":"literal","value":" "},{"type":"hour","value":"00"},{"type":"literal","value":":"},{"type":"minute","value":"07"}],[{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"fm"}]],[[{"type":"month","value":"1"},{"type":"literal","value":"/"},{"type":"day","value":"3"},{"type":"literal","value":"/"},{"type":"year","value":"2027"}],[{"type":"month","value":"01"},{"type":"literal","value":"/"},{"type":"day","value":"03"}],[{"type":"month","value":"January"},{"type":"literal","value":" "},{"type":"day","value":"3"},{"type":"literal","value":", "},{"type":"year","value":"2027"}],[{"type":"weekday","value":"Sun"},{"type":"literal","value":" "},{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"AM"}],[{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"AM"}]],[[{"type":"day","value":"3"},{"type":"literal","value":"."},{"type":"month","value":"1"},{"type":"literal","value":"."},{"type":"year","value":"2027"}],[{"type":"day","value":"03"},{"type":"literal","value":"."},{"type":"month","value":"01"},{"type":"literal","value":"."}],[{"type":"day","value":"3"},{"type":"literal","value":". "},{"type":"month","value":"Januar"},{"type":"literal","value":" "},{"type":"year","value":"2027"}],[{"type":"weekday","value":"So."},{"type":"literal","value":", "},{"type":"hour","value":"00"},{"type":"literal","value":":"},{"type":"minute","value":"07"}],[{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"AM"}]],[[{"type":"day","value":"03"},{"type":"literal","value":"/"},{"type":"month","value":"01"},{"type":"literal","value":"/"},{"type":"year","value":"2027"}],[{"type":"day","value":"03"},{"type":"literal","value":"/"},{"type":"month","value":"01"}],[{"type":"day","value":"3"},{"type":"literal","value":" "},{"type":"month","value":"janvier"},{"type":"literal","value":" "},{"type":"year","value":"2027"}],[{"type":"weekday","value":"dim."},{"type":"literal","value":" "},{"type":"hour","value":"00"},{"type":"literal","value":":"},{"type":"minute","value":"07"}],[{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"AM"}]],[[{"type":"year","value":"2027"},{"type":"literal","value":"/"},{"type":"month","value":"1"},{"type":"literal","value":"/"},{"type":"day","value":"3"}],[{"type":"month","value":"01"},{"type":"literal","value":"/"},{"type":"day","value":"03"}],[{"type":"year","value":"2027"},{"type":"literal","value":"年"},{"type":"month","value":"1"},{"type":"literal","value":"月"},{"type":"day","value":"3"},{"type":"literal","value":"日"}],[{"type":"hour","value":"0"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":" ("},{"type":"weekday","value":"日"},{"type":"literal","value":")"}],[{"type":"dayPeriod","value":"午前"},{"type":"hour","value":"0"},{"type":"literal","value":":"},{"type":"minute","value":"07"}]],[[{"type":"year","value":"2027"},{"type":"literal","value":"/"},{"type":"month","value":"1"},{"type":"literal","value":"/"},{"type":"day","value":"3"}],[{"type":"month","value":"01"},{"type":"literal","value":"/"},{"type":"day","value":"03"}],[{"type":"year","value":"2027"},{"type":"literal","value":"年"},{"type":"month","value":"1"},{"type":"literal","value":"月"},{"type":"day","value":"3"},{"type":"literal","value":"日"}],[{"type":"weekday","value":"周日"},{"type":"hour","value":"00"},{"type":"literal","value":":"},{"type":"minute","value":"07"}],[{"type":"dayPeriod","value":"上午"},{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"}]],[[{"type":"day","value":"03"},{"type":"literal","value":"/"},{"type":"month","value":"01"},{"type":"literal","value":"/"},{"type":"year","value":"2027"}],[{"type":"day","value":"03"},{"type":"literal","value":"/"},{"type":"month","value":"01"}],[{"type":"day","value":"3"},{"type":"literal","value":" "},{"type":"month","value":"January"},{"type":"literal","value":" "},{"type":"year","value":"2027"}],[{"type":"weekday","value":"Sun"},{"type":"literal","value":" "},{"type":"hour","value":"00"},{"type":"literal","value":":"},{"type":"minute","value":"07"}],[{"type":"hour","value":"12"},{"type":"literal","value":":"},{"type":"minute","value":"07"},{"type":"literal","value":"\u202f"},{"type":"dayPeriod","value":"am"}]]]"#
    );
}

/// The widths reported are those of the pattern, not the ones asked for: a minute next to an hour is "2-digit".
#[test]
fn resolved_options() {
    assert_eq!(
        eval(
            r#"L.map((l) => [{}, { month: '2-digit', day: '2-digit' }, { hour: 'numeric', minute: 'numeric' }, { hour: 'numeric', hour12: true }, { year: 'numeric', month: 'long' }, { dateStyle: 'short', timeStyle: 'short' }, { minute: 'numeric' }].map((options) => new Intl.DateTimeFormat(l, { timeZone: 'UTC', ...options }).resolvedOptions()))"#
        ),
        r#"[[{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"2-digit","day":"2-digit"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"2-digit","minute":"2-digit"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"long"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"sv-SE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric","day":"numeric"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric","minute":"2-digit"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"long"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"dateStyle":"short","timeStyle":"short"},{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric","day":"numeric"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"2-digit","minute":"2-digit"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"long"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"2-digit","day":"2-digit"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"2-digit","minute":"2-digit"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"long"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric","day":"numeric"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"numeric","minute":"2-digit"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h11","hour12":true,"hour":"numeric"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric","day":"numeric"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"2-digit","minute":"2-digit"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"numeric"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"zh-CN","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}],[{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"2-digit","day":"2-digit"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","month":"2-digit","day":"2-digit"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"hour":"2-digit","minute":"2-digit"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h12","hour12":true,"hour":"numeric"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"long"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"dateStyle":"short","timeStyle":"short"},{"locale":"en-GB","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","minute":"numeric"}]]"#
    );
}

/// toLocaleString is the date and the time, toLocaleDateString the date, toLocaleTimeString the time; a field from the other side does not drop the defaults.
#[test]
fn date_methods_defaults() {
    assert_eq!(
        eval(
            r#"L.map((l) => { const d = new Date(AT[0]); const o = { timeZone: 'UTC' }; return [d.toLocaleString(l, o), d.toLocaleDateString(l, o), d.toLocaleTimeString(l, o), d.toLocaleDateString(l, { ...o, hour: 'numeric' }), d.toLocaleTimeString(l, { ...o, weekday: 'long' }), d.toLocaleString(l, { ...o, month: 'long' })]; })"#
        ),
        r#"[["2026-10-18 09:30:05","2026-10-18","09:30:05","2026-10-18 09","söndag 09:30:05","oktober"],["10/18/2026, 9:30:05 AM","10/18/2026","9:30:05 AM","10/18/2026, 9 AM","Sunday 9:30:05 AM","October"],["18.10.2026, 09:30:05","18.10.2026","09:30:05","18.10.2026, 09 Uhr","Sonntag, 09:30:05","Oktober"],["18/10/2026 09:30:05","18/10/2026","09:30:05","18/10/2026 09 h","dimanche 09:30:05","octobre"],["2026/10/18 9:30:05","2026/10/18","9:30:05","2026/10/18 9時","9:30:05 (日曜日)","10月"],["2026/10/18 09:30:05","2026/10/18","09:30:05","2026/10/18 9时","星期日09:30:05","十月"],["18/10/2026, 09:30:05","18/10/2026","09:30:05","18/10/2026, 09","Sunday 09:30:05","October"]]"#
    );
}

#[test]
fn date_methods_reject_the_other_style() {
    assert_eq!(
        eval(
            r#"[() => new Date(AT[0]).toLocaleDateString('en-US', { timeStyle: 'short' }), () => new Date(AT[0]).toLocaleTimeString('en-US', { dateStyle: 'short' })].map((run) => { try { run(); return 'no error'; } catch (error) { return error.name + ': ' + error.message; } })"#
        ),
        r#"["TypeError: Invalid option : timeStyle","TypeError: Invalid option : dateStyle"]"#
    );
}
