// node:abort / abort -- AbortController and AbortSignal as a module (the same objects as the globals).

/** AbortController and AbortSignal: the very globals, as a module. */
declare module "node:abort" {
    /** The global AbortController. */
    export var AbortController: typeof globalThis.AbortController;
    export type AbortController = globalThis.AbortController;
    /** The global AbortSignal. */
    export var AbortSignal: typeof globalThis.AbortSignal;
    export type AbortSignal = globalThis.AbortSignal;
}

declare module "abort" {
    export * from "node:abort";
}
