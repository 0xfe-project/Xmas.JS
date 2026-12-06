// The global `performance` and `PerformanceObserver` (runtime/js/perf_hooks.js).
//
// Only `performance` and `PerformanceObserver` are on globalThis. The entry classes
// (PerformanceEntry, PerformanceMark, PerformanceMeasure) and Performance itself are exported
// from node:perf_hooks; here they exist as types only.
// Entry types are only "mark" and "measure": there is no resource, navigation, gc or
// function timing.

/** One recorded timing. */
interface PerformanceEntry {
    readonly name: string;
    readonly entryType: string;
    /** Milliseconds since the time origin. */
    readonly startTime: number;
    /** Milliseconds; 0 for marks. */
    readonly duration: number;
    toJSON(): { name: string; entryType: string; startTime: number; duration: number };
}

/** An entry made by `performance.mark`. */
interface PerformanceMark extends PerformanceEntry {
    readonly entryType: "mark";
    /** The `detail` passed to `mark`, or null. */
    readonly detail: unknown;
    toJSON(): { name: string; entryType: string; startTime: number; duration: number; detail: unknown };
}

/** An entry made by `performance.measure`. */
interface PerformanceMeasure extends PerformanceEntry {
    readonly entryType: "measure";
    /** The `detail` passed to `measure`, or null. */
    readonly detail: unknown;
    toJSON(): { name: string; entryType: string; startTime: number; duration: number; detail: unknown };
}

interface PerformanceMarkOptions {
    /** Extra data kept on the entry. */
    detail?: unknown;
    /** Overrides the timestamp (milliseconds since the time origin). */
    startTime?: number;
}

interface PerformanceMeasureOptions {
    detail?: unknown;
    /** A mark name or a timestamp; defaults to now. */
    start?: string | number;
    /** A mark name or a timestamp; defaults to now. Ignored when `duration` is given. */
    end?: string | number;
    duration?: number;
}

/** What `eventLoopUtilization` returns; always all zeros in Xmas.JS. */
interface EventLoopUtilization {
    idle: number;
    active: number;
    utilization: number;
}

/**
 * The performance timeline. An EventTarget, though it never dispatches events.
 * Entries are kept until cleared; there is no buffer limit.
 */
interface Performance extends EventTarget {
    /** High-resolution milliseconds since the time origin. */
    now(): number;
    /** The process start, in milliseconds since the Unix epoch. */
    readonly timeOrigin: number;
    /** Records and returns a mark. */
    mark(name: string, options?: PerformanceMarkOptions): PerformanceMark;
    /**
     * Records and returns a measure between two marks or timestamps (each defaults to now).
     * Throws if a named mark does not exist.
     */
    measure(name: string, startOrOptions?: string | number | PerformanceMeasureOptions, endMark?: string | number): PerformanceMeasure;
    getEntries(): PerformanceEntry[];
    getEntriesByType(type: string): PerformanceEntry[];
    getEntriesByName(name: string, type?: string): PerformanceEntry[];
    /** Removes marks named `name`, or all marks. */
    clearMarks(name?: string): void;
    /** Removes measures named `name`, or all measures. */
    clearMeasures(name?: string): void;
    toJSON(): { timeOrigin: number };
    /** Not measured in Xmas.JS: always `{ idle: 0, active: 0, utilization: 0 }`. Arguments are ignored. */
    eventLoopUtilization(): EventLoopUtilization;
    /** No-op in Xmas.JS: resource timing entries are not recorded. */
    markResourceTiming(...args: unknown[]): void;
}

/** The list a PerformanceObserver callback receives. */
interface PerformanceObserverEntryList {
    getEntries(): PerformanceEntry[];
    getEntriesByType(type: string): PerformanceEntry[];
    getEntriesByName(name: string, type?: string): PerformanceEntry[];
}

type PerformanceObserverCallback = (entries: PerformanceObserverEntryList, observer: PerformanceObserver) => void;

interface PerformanceObserverInit {
    /** Entry types to observe; takes precedence over `type`. */
    entryTypes?: string[];
    type?: string;
    /** Also deliver the entries already recorded. */
    buffered?: boolean;
}

/** Calls back (in a microtask batch) with new entries of the observed types from the global `performance`. */
interface PerformanceObserver {
    /** Starts (or re-targets) observation. Throws a TypeError if neither `entryTypes` nor `type` is given. */
    observe(options: PerformanceObserverInit): void;
    disconnect(): void;
    /** Takes the entries not yet delivered. */
    takeRecords(): PerformanceEntry[];
}

declare var PerformanceObserver: {
    prototype: PerformanceObserver;
    new (callback: PerformanceObserverCallback): PerformanceObserver;
    /** Always `["mark", "measure"]`. */
    readonly supportedEntryTypes: readonly string[];
};

declare var performance: Performance;
