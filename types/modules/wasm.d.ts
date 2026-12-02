// node:wasm / wasm: the global WebAssembly namespace as a module (an Xmas.JS module, not a Node one).

declare module "node:wasm" {
    /** The global WebAssembly namespace. */
    export var WebAssembly: typeof globalThis.WebAssembly;
    /** The WebAssembly types, so `WebAssembly.Instance` works as a type through this import too. */
    export namespace WebAssembly {
        type CompileError = globalThis.WebAssembly.CompileError;
        type LinkError = globalThis.WebAssembly.LinkError;
        type RuntimeError = globalThis.WebAssembly.RuntimeError;
        type Module = globalThis.WebAssembly.Module;
        type Instance = globalThis.WebAssembly.Instance;
        type Memory = globalThis.WebAssembly.Memory;
        type MemoryDescriptor = globalThis.WebAssembly.MemoryDescriptor;
        type Table = globalThis.WebAssembly.Table;
        type Global = globalThis.WebAssembly.Global;
        type Exports = globalThis.WebAssembly.Exports;
        type ExportValue = globalThis.WebAssembly.ExportValue;
        type Imports = globalThis.WebAssembly.Imports;
        type ModuleImports = globalThis.WebAssembly.ModuleImports;
        type ImportValue = globalThis.WebAssembly.ImportValue;
        type ImportExportKind = globalThis.WebAssembly.ImportExportKind;
        type ModuleExportDescriptor = globalThis.WebAssembly.ModuleExportDescriptor;
        type ModuleImportDescriptor = globalThis.WebAssembly.ModuleImportDescriptor;
        type WebAssemblyInstantiatedSource = globalThis.WebAssembly.WebAssemblyInstantiatedSource;
    }
    /** The default export is the WebAssembly namespace itself. */
    const wasm: typeof globalThis.WebAssembly;
    export default wasm;
}

declare module "wasm" {
    export * from "node:wasm";
    export { default } from "node:wasm";
}
