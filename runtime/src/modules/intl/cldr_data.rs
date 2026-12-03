//! The CLDR facts a date format needs, for a handful of locales.
//!
//! This is not ICU: it is the small part of the CLDR date data a DateTimeFormat uses -- the four
//! style patterns, the month and weekday names, the day-period markers, and whether the locale
//! counts in 12 or 24 hours by default. A locale that is not in the table falls back to the one
//! whose language matches, then to en-US.
//!
//! The patterns are CLDR patterns (UTS #35): y year, M/L month, d day, E/e/c weekday, H hour
//! 0-23, h hour 1-12, m minute, s second, a day period, z time zone, and 'quoted literal text'.

use temporal_rs::ZonedDateTime;

use super::Fields;

pub(super) struct Locale {
    pub date: [&'static str; 4],
    pub time: [&'static str; 4],
    /// How the date and the time are joined: {1} is the date, {0} the time.
    pub join: &'static str,
    pub months_wide: [&'static str; 12],
    pub months_abbr: [&'static str; 12],
    pub days_wide: [&'static str; 7],
    pub days_abbr: [&'static str; 7],
    pub am: &'static str,
    pub pm: &'static str,
    pub hour12: bool,
}

/// The index of a style name in `Locale::date` and `Locale::time`. "medium" is the style a
/// missing date field resolves to.
pub(super) fn style_index(style: Option<&str>) -> usize {
    match style {
        Some("full") => 0,
        Some("long") => 1,
        Some("short") => 3,
        _ => 2,
    }
}

/// The locale a tag resolves to: the language and region when the table has them, the language
/// alone when it only has that, en-US otherwise.
pub(super) fn lookup(tag: &str) -> &'static Locale {
    let lower = tag.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split(['-', '_']).collect();
    let language = parts.first().copied().unwrap_or("en");
    let region = parts.get(1).copied().unwrap_or("");
    match language {
        "en" => match region {
            "gb" | "au" | "nz" | "ie" | "za" | "in" => &EN_GB,
            _ => &EN_US,
        },
        "sv" => &SV,
        "de" => &DE,
        "fr" => &FR,
        "es" => &ES,
        "ja" => &JA,
        "zh" => &ZH,
        _ => &EN_US,
    }
}

static EN_US: Locale = Locale {
    date: ["EEEE, MMMM d, y", "MMMM d, y", "MMM d, y", "M/d/yy"],
    time: ["h:mm:ss a zzzz", "h:mm:ss a z", "h:mm:ss a", "h:mm a"],
    join: "{1}, {0}",
    months_wide: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    months_abbr: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    days_wide: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    days_abbr: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    am: "AM",
    pm: "PM",
    hour12: true,
};

static EN_GB: Locale = Locale {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    join: "{1}, {0}",
    months_wide: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    months_abbr: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    days_wide: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    days_abbr: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    am: "am",
    pm: "pm",
    hour12: false,
};

static SV: Locale = Locale {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "y-MM-dd"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    join: "{1} {0}",
    months_wide: [
        "januari",
        "februari",
        "mars",
        "april",
        "maj",
        "juni",
        "juli",
        "augusti",
        "september",
        "oktober",
        "november",
        "december",
    ],
    months_abbr: [
        "jan.", "feb.", "mars", "apr.", "maj", "juni", "juli", "aug.", "sep.", "okt.", "nov.",
        "dec.",
    ],
    days_wide: [
        "söndag", "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag",
    ],
    days_abbr: ["sön", "mån", "tis", "ons", "tors", "fre", "lör"],
    am: "fm",
    pm: "em",
    hour12: false,
};

static DE: Locale = Locale {
    date: ["EEEE, d. MMMM y", "d. MMMM y", "dd.MM.y", "dd.MM.yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    join: "{1}, {0}",
    months_wide: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    months_abbr: [
        "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.", "Nov.",
        "Dez.",
    ],
    days_wide: [
        "Sonntag",
        "Montag",
        "Dienstag",
        "Mittwoch",
        "Donnerstag",
        "Freitag",
        "Samstag",
    ],
    days_abbr: ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
    am: "AM",
    pm: "PM",
    hour12: false,
};

static FR: Locale = Locale {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    join: "{1} {0}",
    months_wide: [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ],
    months_abbr: [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ],
    days_wide: [
        "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
    ],
    days_abbr: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
    am: "AM",
    pm: "PM",
    hour12: false,
};

static ES: Locale = Locale {
    date: [
        "EEEE, d 'de' MMMM 'de' y",
        "d 'de' MMMM 'de' y",
        "d MMM y",
        "d/M/yy",
    ],
    time: ["H:mm:ss zzzz", "H:mm:ss z", "H:mm:ss", "H:mm"],
    join: "{1}, {0}",
    months_wide: [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ],
    months_abbr: [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ],
    days_wide: [
        "domingo",
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
    ],
    days_abbr: ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
    am: "a. m.",
    pm: "p. m.",
    hour12: false,
};

static JA: Locale = Locale {
    date: ["y年M月d日EEEE", "y年M月d日", "y/MM/dd", "y/MM/dd"],
    time: ["H時mm分ss秒 zzzz", "H:mm:ss z", "H:mm:ss", "H:mm"],
    join: "{1} {0}",
    months_wide: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    months_abbr: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    days_wide: [
        "日曜日",
        "月曜日",
        "火曜日",
        "水曜日",
        "木曜日",
        "金曜日",
        "土曜日",
    ],
    days_abbr: ["日", "月", "火", "水", "木", "金", "土"],
    am: "午前",
    pm: "午後",
    hour12: false,
};

static ZH: Locale = Locale {
    date: ["y年M月d日EEEE", "y年M月d日", "y年M月d日", "y/M/d"],
    time: ["zzzz HH:mm:ss", "z HH:mm:ss", "HH:mm:ss", "HH:mm"],
    join: "{1} {0}",
    months_wide: [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    months_abbr: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    days_wide: [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    days_abbr: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"],
    am: "上午",
    pm: "下午",
    hour12: false,
};

/// The pattern a set of options asks for.
///
/// A field nobody named is absent from the pattern, which is what makes `{ weekday: "long" }`
/// alone render "Sunday" and nothing else. A named style (dateStyle/timeStyle) supplies the whole
/// date or the whole time, and the two are joined with the locale's own join pattern.
fn pattern_for(locale: &'static Locale, fields: &Fields) -> String {
    let mut date = String::new();
    let day = fields.day.is_some();
    let year = fields.year.is_some();
    let wordy = fields
        .month
        .as_deref()
        .map(|month| month.len() > 1)
        .unwrap_or(false);
    let word_order = locale.date[3].starts_with('d');
    if let Some(weekday) = fields.weekday.as_deref() {
        date.push_str(match weekday {
            "long" => "EEEE",
            "narrow" => "EEEEE",
            _ => "E",
        });
    }
    if let Some(style) = fields.date_style.as_deref() {
        if !date.is_empty() {
            date.push_str(", ");
        }
        date.push_str(locale.date[style_index(Some(style))]);
    } else if fields.month.is_some() || day || year {
        let skeleton = date_pattern(
            fields.month.as_deref(),
            fields.day.as_deref(),
            fields.year.as_deref(),
            locale,
        );
        if !skeleton.is_empty() {
            if !date.is_empty() {
                date.push_str(if wordy && word_order { " " } else { ", " });
            }
            date.push_str(&skeleton);
        }
    }

    let mut time = String::new();
    if let Some(style) = fields.time_style.as_deref() {
        time.push_str(locale.time[style_index(Some(style))]);
    } else if fields.hour.is_some() || fields.minute.is_some() || fields.second.is_some() {
        let hour12 = fields.hour12.unwrap_or(locale.hour12);
        time.push_str(&time_pattern(
            fields.hour.as_deref(),
            fields.minute.as_deref(),
            fields.second.as_deref(),
            hour12,
        ));
    }
    if let Some(zone) = fields
        .time_zone_name
        .as_deref()
        .or(fields.second_zone.as_deref())
    {
        if !time.is_empty() {
            time.push(' ');
        }
        time.push_str(zone_pattern(zone));
    }

    // {1} is the date and {0} the time in a CLDR join pattern. A bare specifier with neither
    // field is the date and the time in the locale's own default style: that is what a
    // DateTimeFormat with no options renders.
    match (date.is_empty(), time.is_empty()) {
        (false, false) => locale.join.replace("{1}", &date).replace("{0}", &time),
        (false, true) => date,
        (true, false) => time,
        (true, true) => locale
            .join
            .replace("{1}", locale.date[2])
            .replace("{0}", locale.time[2]),
    }
}

/// The pattern for month, day and year alone.
///
/// CLDR gives one skeleton per length of the month rather than one for "some of the three", and the
/// order and the separators travel with it. A named month is a word, so it takes the locale's word
/// order; a numeric month keeps its skeleton's punctuation. The year goes where the skeleton's
/// year is: en-US writes "M/d/y", en-GB "dd/MM/y", sv-SE "y-MM-dd".
///
/// When the caller named no month there is no skeleton to follow, and the pattern is built from
/// the fields named in the locale's own order.
fn date_pattern(
    month: Option<&str>,
    day: Option<&str>,
    year: Option<&str>,
    locale: &'static Locale,
) -> String {
    let day_field = match day {
        Some("2-digit") => "dd",
        Some(_) => "d",
        None => "",
    };
    let year_field = match year {
        Some("2-digit") => "yy",
        Some(_) => "y",
        None => "",
    };
    let month = match month {
        Some("2-digit") => "MM",
        Some("numeric") => "M",
        Some("short") => "MMM",
        Some("long") => "MMMM",
        Some("narrow") => "MMMMM",
        Some(_) | None => "",
    };
    if month.is_empty() {
        return match (day_field.is_empty(), year_field.is_empty()) {
            (false, false) => format!("{day_field} {year_field}"),
            (false, true) => day_field.to_string(),
            (true, false) => year_field.to_string(),
            (true, true) => String::new(),
        };
    }
    // Only the three numeric-day skeletons are spelled out here; a named month is a word and is
    // written in the word order the style patterns already show.
    let skeleton = if month.len() > 1 {
        if locale.date[3].starts_with('d') {
            "d MMM y"
        } else {
            "MMM d, y"
        }
    } else {
        match locale.date[3] {
            "dd/MM/y" => "dd/MM/y",
            "dd.MM.yy" => "dd.MM.yy",
            "d/M/yy" => "d/M/yy",
            "y/MM/dd" => "y/MM/dd",
            "y/M/d" => "y/M/d",
            _ => "M/d/y",
        }
    };
    // A field the caller did not name leaves a hole where its letters were, and a hole swallows
    // the punctuation next to it: the skeleton "dd/MM/y" asked for only a day renders "18", not
    // "18/".
    let mut out = String::with_capacity(skeleton.len() + 4);
    let mut run = String::new();
    let mut pending = String::new();
    let mut emitted = false;
    fn flush(
        out: &mut String,
        run: &mut String,
        pending: &mut String,
        emitted: &mut bool,
        month: &str,
        day_field: &str,
        year_field: &str,
    ) {
        let rendered = if run.contains('M') {
            month
        } else if run.contains('d') {
            day_field
        } else if run.contains('y') {
            year_field
        } else {
            ""
        };
        run.clear();
        if rendered.is_empty() {
            return;
        }
        out.push_str(pending);
        pending.clear();
        out.push_str(rendered);
        *emitted = true;
    }
    for character in skeleton.chars() {
        if matches!(character, 'M' | 'd' | 'y') {
            if !run.is_empty() {
                flush(
                    &mut out,
                    &mut run,
                    &mut pending,
                    &mut emitted,
                    month,
                    day_field,
                    year_field,
                );
                if emitted {
                    out.push_str(&pending);
                    pending.clear();
                }
            }
            run.push(character);
        } else if !run.is_empty() {
            flush(
                &mut out,
                &mut run,
                &mut pending,
                &mut emitted,
                month,
                day_field,
                year_field,
            );
            pending.push(character);
        } else if !emitted {
            continue;
        } else {
            pending.push(character);
        }
    }
    flush(
        &mut out,
        &mut run,
        &mut pending,
        &mut emitted,
        month,
        day_field,
        year_field,
    );
    out
}

/// A field asked for as "numeric" is still zero padded: that is what Intl.DateTimeFormat
/// renders for every hour, minute and second, and what a caller assembling an ISO-like time from
/// the parts expects. Only a year drops its padding.
fn time_pattern(
    hour: Option<&str>,
    minute: Option<&str>,
    second: Option<&str>,
    hour12: bool,
) -> String {
    let mut out = String::new();
    if hour.is_some() {
        out.push_str(if hour12 { "hh" } else { "HH" });
    }
    if minute.is_some() {
        if !out.is_empty() {
            out.push(':');
        }
        out.push_str("mm");
    }
    if second.is_some() {
        if !out.is_empty() {
            out.push(':');
        }
        out.push_str("ss");
    }
    if hour12 && hour.is_some() {
        out.push_str(" a");
    }
    out
}

fn zone_pattern(style: &str) -> &'static str {
    match style {
        "long" => "zzzz",
        "longOffset" => "OOOO",
        "short" => "z",
        "shortGeneric" => "v",
        "longGeneric" => "vvvv",
        _ => "O",
    }
}

/// One piece of a formatted value: a field and what it rendered as, or literal text between.
pub(super) struct Part {
    pub kind: &'static str,
    pub value: String,
}

/// Format an instant in a zone, as the whole text and as the parts it is made of.
pub(super) fn render_parts(
    zoned: &ZonedDateTime,
    fields: &Fields,
    locale_tag: &str,
) -> (String, Vec<Part>) {
    let table = lookup(locale_tag);
    let pattern = pattern_for(table, fields);
    let mut parts = Vec::with_capacity(16);
    let text = format_pattern(zoned, &pattern, table, &mut parts);
    (text, parts)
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

fn push_field(parts: &mut Vec<Part>, kind: &'static str, value: String) {
    parts.push(Part { kind, value });
}

fn format_pattern(
    zoned: &ZonedDateTime,
    pattern: &str,
    locale: &'static Locale,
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
                let rendered = month(zoned.month() as i64, width, locale);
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
                let rendered = if width >= 4 {
                    locale.days_wide[index].to_string()
                } else if width == 5 {
                    first_grapheme(locale.days_wide[index]).to_string()
                } else {
                    locale.days_abbr[index].to_string()
                };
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
                let rendered = zone(zoned, width, character);
                field(&mut out, parts, &mut literal, "timeZoneName", rendered);
            }
            other => literal.push(other),
        }
    }
    push_literal(parts, &literal);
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
    push_field(parts, kind, value);
}

fn first_grapheme(text: &str) -> &str {
    let end = text
        .char_indices()
        .nth(1)
        .map(|(at, _)| at)
        .unwrap_or(text.len());
    &text[..end]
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

fn month(month: i64, width: usize, locale: &'static Locale) -> String {
    let index = (month - 1).clamp(0, 11) as usize;
    match width {
        1 => format!("{month}"),
        2 => format!("{month:02}"),
        3 => locale.months_abbr[index].to_string(),
        5 => first_grapheme(locale.months_wide[index]).to_string(),
        _ => locale.months_wide[index].to_string(),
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
fn zone(zoned: &ZonedDateTime, width: usize, letter: char) -> String {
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
        let text = zoned.offset().to_string();
        let sign = &text[..1];
        let hours = text[1..3].trim_start_matches('0');
        let hours = if hours.is_empty() { "0" } else { hours };
        let minutes = &text[4..];
        if minutes == "00" {
            return format!("GMT{sign}{hours}");
        }
        return format!("GMT{sign}{hours}:{minutes}");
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
