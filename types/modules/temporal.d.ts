// node:temporal / temporal: the global Temporal (TypeScript's lib.esnext.temporal) as a module.
//
// Gaps against the spec in Xmas.JS (runtime/docs/temporal.md):
// - `toLocaleString` is `toString` (no ICU data).
// - Calendars carry only their id; non-ISO calendars are rebuilt from ISO fields by `with`,
//   `PlainYearMonth.toPlainDate` and `PlainMonthDay.toPlainDate`.
// - `relativeTo` is not read by `Duration.round` / `Duration.total`.
// - `Temporal.Now.timeZoneId()` always answers "UTC" (the host zone is not read).

declare module "node:temporal" {
    /**
     * The global Temporal namespace. See the gaps above: `toLocaleString` is `toString`,
     * `relativeTo` is ignored, and `Temporal.Now.timeZoneId()` is always "UTC".
     */
    export var Temporal: typeof globalThis.Temporal;
    /** The Temporal value types, so `Temporal.PlainDate` works as a type through this import too. */
    export namespace Temporal {
        type PlainDate = globalThis.Temporal.PlainDate;
        type PlainTime = globalThis.Temporal.PlainTime;
        type PlainDateTime = globalThis.Temporal.PlainDateTime;
        type ZonedDateTime = globalThis.Temporal.ZonedDateTime;
        type Duration = globalThis.Temporal.Duration;
        type Instant = globalThis.Temporal.Instant;
        type PlainYearMonth = globalThis.Temporal.PlainYearMonth;
        type PlainMonthDay = globalThis.Temporal.PlainMonthDay;
        type PlainDateLike = globalThis.Temporal.PlainDateLike;
        type PlainTimeLike = globalThis.Temporal.PlainTimeLike;
        type PlainDateTimeLike = globalThis.Temporal.PlainDateTimeLike;
        type ZonedDateTimeLike = globalThis.Temporal.ZonedDateTimeLike;
        type DurationLike = globalThis.Temporal.DurationLike;
        type InstantLike = globalThis.Temporal.InstantLike;
        type PlainYearMonthLike = globalThis.Temporal.PlainYearMonthLike;
        type PlainMonthDayLike = globalThis.Temporal.PlainMonthDayLike;
        type TimeZoneLike = globalThis.Temporal.TimeZoneLike;
        type CalendarLike = globalThis.Temporal.CalendarLike;
        type DurationLikeObject = globalThis.Temporal.DurationLikeObject;
        type DateUnit = globalThis.Temporal.DateUnit;
        type TimeUnit = globalThis.Temporal.TimeUnit;
    }
    /** The default export is the Temporal namespace itself. */
    const temporal: typeof globalThis.Temporal;
    export default temporal;
}

declare module "temporal" {
    export * from "node:temporal";
    export { default } from "node:temporal";
}
