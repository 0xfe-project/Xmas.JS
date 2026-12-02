// xmas:realm — runtime/js/realm.js over src/modules/realm.rs.

/**
 * Evaluate a source string as an ES module (TypeScript too, chosen by the identifier's extension),
 * with an optional linker deciding what its imports mean, and a kill switch that interrupts it.
 *
 * A realm here is NOT a separate global environment: code it evaluates runs in the caller's own
 * context with the same globalThis and built-in prototypes. What a realm owns is a name, a kill flag
 * and the evaluations started through it. Modules given with `provide()` are shared by every realm
 * of the runtime.
 */
declare module "xmas:realm" {
    /** Options of {@link createRealm}. */
    export interface RealmOptions {
        /** Used in error messages ("realm "name" was killed"). Default `"realm"`. */
        name?: string;
    }

    /** A linker answer: module text to compile. Made by `realm.source()`. */
    export interface SourceAnswer {
        source: string;
        identifier: string | undefined;
    }

    /** A linker answer: a module made of these values. Made by `realm.values()`. */
    export interface ValuesAnswer {
        values: Record<string, unknown>;
        identifier: string | undefined;
    }

    /** A linker answer: a module already registered under this name. Made by `realm.named()`. */
    export interface NamedAnswer {
        module: string;
    }

    export type LinkerAnswer = SourceAnswer | ValuesAnswer | NamedAnswer;

    /**
     * Decides what an import means. Called with each specifier the source statically imports (and
     * `import("literal")`), and the identifier of the importing module, before anything is linked.
     * `undefined`/`null` leaves the specifier to the runtime's own resolution. Specifiers computed at
     * run time never reach it.
     */
    export type Linker = (
        specifier: string,
        referrer: string,
    ) => LinkerAnswer | null | undefined | PromiseLike<LinkerAnswer | null | undefined>;

    /** Options of `evaluate`. */
    export interface EvaluateOptions {
        /** The module's name: its extension picks JavaScript or TypeScript, and relative imports resolve against it. Default `"esm.js"`. */
        identifier?: string;
        /** See {@link Linker}. */
        linker?: Linker;
    }

    /** What `evaluate` resolves with. */
    export interface Evaluation {
        /** The module's default export; `undefined` when it has none. */
        value: unknown;
        /** The identifier it was evaluated under. */
        identifier: string;
    }

    /** One realm. Once it is killed, `evaluate`, `eval`, `parses` and `provide` throw `Error('realm "name" was killed')`. */
    export class Realm {
        constructor(options?: RealmOptions);
        /** Its name. */
        readonly name: string;
        /** Whether `kill()` was called. */
        readonly killed: boolean;
        /**
         * Compile, link and evaluate `source` as a module. Resolves when it has finished, top-level
         * await included; rejects with its error, or when the realm is killed meanwhile. Each call
         * evaluates afresh even under the same identifier. Throws TypeError for a non-string source.
         */
        evaluate(source: string, options?: EvaluateOptions): Promise<Evaluation>;
        /**
         * Evaluate one expression (as `export default (expression)`) and resolve with its value.
         * A statement list is a syntax error; write a function as `"(function () {})"`.
         */
        eval(expression: string, options?: { identifier?: string }): Promise<unknown>;
        /** Whether `source` compiles as a module. Nothing is linked or run. */
        parses(source: string, options?: { identifier?: string }): boolean;
        /**
         * Make `exports` importable as `specifier` (each key a named export, `default` included).
         * The name is registered for the whole runtime, not only this realm; providing it again
         * replaces it, also for importers that already hold its namespace.
         */
        provide(specifier: string, exports: Record<string, unknown>): void;
        /** A linker answer: compile `text` as the module `identifier` (default: the specifier). */
        source(text: string, identifier?: string): SourceAnswer;
        /** A linker answer: a module whose exports are these values. */
        values(exports: Record<string, unknown>, identifier?: string): ValuesAnswer;
        /** A linker answer: the module already registered as `name`. */
        named(name: string): NamedAnswer;
        /**
         * Stop the realm: code of it running now is interrupted at its next statement, pending
         * evaluations reject, and later calls throw.
         */
        kill(): void;
    }

    /** `new Realm(options)`. */
    export function createRealm(options?: RealmOptions): Realm;

    /** {@link createRealm}. */
    export default createRealm;
}
