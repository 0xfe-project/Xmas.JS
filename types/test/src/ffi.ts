// Usage checks for xmas:ffi (libc build only). Type-checked only, never run.

import ffi, { cc, dlopen, linkSymbols, CFunction, FFIType, JSCallback, CString, ptr, toArrayBuffer, toBuffer, read, suffix } from "xmas:ffi";

function ffiModule(): void {
    const ext: "dylib" | "so" | "dll" = suffix;
    const lib = dlopen(`libc.${ext}`, {
        strlen: { args: ["cstring"], returns: "usize" },
        abs: { args: [FFIType.i32], returns: FFIType.int },
        qsort: { args: ["ptr", "usize", "usize", "function"], returns: "void" },
    });
    const length: bigint = lib.symbols.strlen("hello");
    const compare = new JSCallback((a: number, b: number) => read.i32(a) - read.i32(b), { args: ["ptr", "ptr"], returns: "i32" });
    const numbers = new Int32Array([3, 1, 2]);
    lib.symbols.qsort(numbers, numbers.length, 4, compare);
    const address: number | null = compare.ptr;
    compare.close();
    lib.close();

    const p: number = ptr(numbers, 4);
    const bytes: ArrayBuffer = toArrayBuffer(p, 0, 8);
    const buffer: Buffer = toBuffer(p, 0, 8);
    const text: string = new CString(p).toString();
    const wide: bigint = read.u64(p, 0);
    const linked = linkSymbols({ f: { args: [], returns: "i32", ptr: p } });
    linked.close();
    const fn = CFunction({ args: ["f64"], returns: "f64", ptr: 0n });
    fn.close();
    const again = ffi.dlopen(null, {});
    const where: number = lib.symbols.abs.ptr;

    const serviceMain = new JSCallback(() => {}, { args: [FFIType.u32, FFIType.ptr], returns: FFIType.void, threadsafe: true });
    const isThreadsafe: boolean = serviceMain.threadsafe;
    const compiled = cc({
        source: new URL("./last-error.c", "file:///tmp/"),
        define: { SHIFT: "1" },
        include: ["/usr/include"],
        flags: "-O2",
        symbols: { bind_errors: { args: ["ptr", "ptr"], returns: "void" } },
    });
    compiled.symbols.bind_errors(where, where);
    compiled.close();
    // @ts-expect-error cc() takes no library
    cc({ source: "x.c", library: ["m"], symbols: {} });
    void [length, address, bytes, buffer, text, wide, again, isThreadsafe];
}
void ffiModule;
