// The global WebAssembly namespace (runtime/js/wasm.js, runtime/src/modules/wasm.rs,
// runtime/docs/wasm.md), on the WNJR engine.
//
// What v1 does not do:
// - `new WebAssembly.Table()` and `new WebAssembly.Global()` throw a TypeError; tables and globals
//   only come from an instance's exports. There is no `Table.prototype.grow`, no `Memory.prototype.toResizableBuffer`,
//   no `Tag`/`Exception`.
// - Imports may only be functions: a module that imports a memory, table, global or tag fails with
//   a LinkError.
// - `Module.exports`, `Module.imports` and `Module.customSections` always return [].
// - `externref` values are not exercised; grow notifications across agents are not delivered.
// - The streaming functions read the whole body, then compile.

declare namespace WebAssembly {
    /** Thrown when bytes do not compile. A plain Error subclass. */
    interface CompileError extends Error {}
    var CompileError: {
        prototype: CompileError;
        new (message?: string): CompileError;
    };

    /** Thrown when an import is missing or is not a function. */
    interface LinkError extends Error {}
    var LinkError: {
        prototype: LinkError;
        new (message?: string): LinkError;
    };

    /** Thrown when wasm traps, or an imported function throws. */
    interface RuntimeError extends Error {}
    var RuntimeError: {
        prototype: RuntimeError;
        new (message?: string): RuntimeError;
    };

    type ImportExportKind = "function" | "global" | "memory" | "table" | "tag";

    interface ModuleExportDescriptor {
        kind: ImportExportKind;
        name: string;
    }

    interface ModuleImportDescriptor {
        kind: ImportExportKind;
        module: string;
        name: string;
    }

    /** A compiled module. */
    interface Module {}
    var Module: {
        prototype: Module;
        /** Compiles synchronously; throws a CompileError for invalid bytes. */
        new (bytes: ArrayBuffer | ArrayBufferView): Module;
        /** Not implemented: always returns []. */
        customSections(moduleObject: Module, sectionName: string): ArrayBuffer[];
        /** Not implemented: always returns [] (throws a TypeError for a non-Module). */
        exports(moduleObject: Module): ModuleExportDescriptor[];
        /** Not implemented: always returns [] (throws a TypeError for a non-Module). */
        imports(moduleObject: Module): ModuleImportDescriptor[];
    };

    /** A function exported by an instance; i64 values cross as BigInt. */
    type ExportValue = ((...args: unknown[]) => unknown) | Global | Memory | Table;

    type Exports = Record<string, ExportValue>;

    /** Only function imports are supported. */
    type ImportValue = (...args: never[]) => unknown;
    type ModuleImports = Record<string, ImportValue>;
    type Imports = Record<string, ModuleImports>;

    /** An instantiated module. */
    interface Instance {
        /** Exported functions, memories, tables and globals (built on first read). */
        readonly exports: Exports;
    }
    var Instance: {
        prototype: Instance;
        /** Instantiates synchronously; throws a LinkError for missing or non-function imports. */
        new (module: Module, importObject?: Imports): Instance;
    };

    interface MemoryDescriptor {
        /** Initial size in 64 KiB pages. */
        initial: number;
        maximum?: number;
        /** A shared memory needs a `maximum`; its buffer is a SharedArrayBuffer. */
        shared?: boolean;
    }

    /** Linear memory. Growing replaces `buffer` with a new object and detaches the old one. */
    interface Memory {
        readonly buffer: ArrayBuffer | SharedArrayBuffer;
        /** Current size in pages (an Xmas.JS extension). */
        readonly length: number;
        /** Grows by `delta` pages; returns the old size, or -1 past the maximum (it does not throw). */
        grow(delta: number): number;
    }
    var Memory: {
        prototype: Memory;
        new (descriptor: MemoryDescriptor): Memory;
    };

    /** A funcref table exported by an instance. */
    interface Table {
        readonly length: number;
        /** The function at `index` (callable from JS), or null. Out of range is a RangeError. */
        get(index: number): ((...args: unknown[]) => unknown) | null;
        /**
         * Sets an element. Only `null`/`undefined` (clearing the slot) is meaningful: a JS function
         * cannot be stored as a funcref yet.
         */
        set(index: number, value?: null): void;
    }
    /** `new WebAssembly.Table()` always throws a TypeError ("not supported yet"). */
    var Table: {
        prototype: Table;
        new (descriptor: unknown): never;
    };

    /** A global exported by an instance. */
    interface Global {
        /** Read and write; writing an immutable global throws a TypeError. i64 is a BigInt. */
        value: unknown;
        valueOf(): unknown;
    }
    /** `new WebAssembly.Global()` always throws a TypeError ("not supported yet"). */
    var Global: {
        prototype: Global;
        new (descriptor: unknown, value?: unknown): never;
    };

    interface WebAssemblyInstantiatedSource {
        module: Module;
        instance: Instance;
    }

    /** Compiles bytes; resolves with a Module or rejects with a CompileError. */
    function compile(bytes: ArrayBuffer | ArrayBufferView): Promise<Module>;

    /**
     * Compiles a Response (or a promise of one), whose Content-Type must be exactly
     * `application/wasm`. The body is read fully before compiling.
     */
    function compileStreaming(source: Response | PromiseLike<Response>): Promise<Module>;

    /** Given bytes: compiles and instantiates. */
    function instantiate(bytes: ArrayBuffer | ArrayBufferView, importObject?: Imports): Promise<WebAssemblyInstantiatedSource>;
    /** Given a Module and no import object: resolves with the Instance. */
    function instantiate(moduleObject: Module): Promise<Instance>;
    /**
     * Given a Module and an import object: resolves with `{ module, instance }` (unlike the spec,
     * which resolves with the Instance).
     */
    function instantiate(moduleObject: Module, importObject: Imports | undefined): Promise<WebAssemblyInstantiatedSource>;

    /** `compileStreaming`, then instantiate. */
    function instantiateStreaming(
        source: Response | PromiseLike<Response>,
        importObject?: Imports,
    ): Promise<WebAssemblyInstantiatedSource>;

    /** True if the bytes are a valid module. */
    function validate(bytes: ArrayBuffer | ArrayBufferView): boolean;
}
