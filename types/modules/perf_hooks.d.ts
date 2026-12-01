// node:perf_hooks (runtime/js/perf_hooks.js). The types live in globals/performance.d.ts.

declare module "node:perf_hooks" {
    /** The global `performance` object. */
    export var performance: globalThis.Performance;

    /** The class of `performance`. `new Performance()` makes an independent timeline that observers do not see. */
    export var Performance: {
        prototype: globalThis.Performance;
        new (): globalThis.Performance;
    };
    export type Performance = globalThis.Performance;

    /** Base class of timeline entries. */
    export var PerformanceEntry: {
        prototype: globalThis.PerformanceEntry;
        new (name: string, entryType: string, startTime: number, duration: number): globalThis.PerformanceEntry;
    };
    export type PerformanceEntry = globalThis.PerformanceEntry;

    /** A mark entry; constructing one directly does not record it. */
    export var PerformanceMark: {
        prototype: globalThis.PerformanceMark;
        new (name: string, options?: PerformanceMarkOptions): globalThis.PerformanceMark;
    };
    export type PerformanceMark = globalThis.PerformanceMark;

    /** A measure entry; constructing one directly does not record it. */
    export var PerformanceMeasure: {
        prototype: globalThis.PerformanceMeasure;
        new (name: string, startTime: number, duration: number, detail?: unknown): globalThis.PerformanceMeasure;
    };
    export type PerformanceMeasure = globalThis.PerformanceMeasure;

    /** The same class as the global `PerformanceObserver`. */
    export var PerformanceObserver: typeof globalThis.PerformanceObserver;
    export type PerformanceObserver = globalThis.PerformanceObserver;

    export type PerformanceObserverEntryList = globalThis.PerformanceObserverEntryList;
    export type PerformanceObserverCallback = globalThis.PerformanceObserverCallback;
    export type EventLoopUtilization = globalThis.EventLoopUtilization;

    /** Node's perf_hooks constants, as fixed values. Nothing in Xmas.JS produces gc/http/net/dns entries. */
    export var constants: {
        readonly NODE_PERFORMANCE_GC_MAJOR: 4;
        readonly NODE_PERFORMANCE_GC_MINOR: 1;
        readonly NODE_PERFORMANCE_GC_INCREMENTAL: 8;
        readonly NODE_PERFORMANCE_GC_WEAKCB: 16;
        readonly NODE_PERFORMANCE_ENTRY_TYPE_GC: "gc";
        readonly NODE_PERFORMANCE_ENTRY_TYPE_HTTP: "http";
        readonly NODE_PERFORMANCE_ENTRY_TYPE_HTTP2: "http2";
        readonly NODE_PERFORMANCE_ENTRY_TYPE_NET: "net";
        readonly NODE_PERFORMANCE_ENTRY_TYPE_DNS: "dns";
        readonly NODE_PERFORMANCE_MILESTONE_START: 0;
        readonly NODE_PERFORMANCE_MILESTONE_ENVIRONMENT: 1;
        readonly NODE_PERFORMANCE_MILESTONE_NODE_START: 2;
        readonly NODE_PERFORMANCE_MILESTONE_V8_START: 3;
        readonly NODE_PERFORMANCE_MILESTONE_LOOP_START: 4;
        readonly NODE_PERFORMANCE_MILESTONE_LOOP_EXIT: 5;
        readonly NODE_PERFORMANCE_MILESTONE_BOOTSTRAP_COMPLETE: 6;
    };

    /**
     * Unlike Node, the default export is the `performance` object itself, not a namespace:
     * `import perf from "node:perf_hooks"; perf.now()`.
     */
    const defaultPerformance: globalThis.Performance;
    export default defaultPerformance;
}

declare module "perf_hooks" {
    export * from "node:perf_hooks";
    export { default } from "node:perf_hooks";
}
