// Tachyon engine built-in global alias for "tachyon:unsafe" raw memory & C-ABI interop.

interface TachyonUnsafe {
    readonly NULL: number;
    alloc(size: number, align?: number): number;
    free(ptr: number, size?: number, align?: number): void;
    add(ptr: number, offset: number): number;
    readI8(ptr: number, offset?: number): number;
    readU8(ptr: number, offset?: number): number;
    readI16(ptr: number, offset?: number): number;
    readU16(ptr: number, offset?: number): number;
    readI32(ptr: number, offset?: number): number;
    readU32(ptr: number, offset?: number): number;
    readI64(ptr: number, offset?: number): number;
    readU64(ptr: number, offset?: number): number;
    readF32(ptr: number, offset?: number): number;
    readF64(ptr: number, offset?: number): number;
    readBool(ptr: number, offset?: number): boolean;
    readPtr(ptr: number, offset?: number): number;
    writeI8(ptr: number, value: number, offset?: number): void;
    writeU8(ptr: number, value: number, offset?: number): void;
    writeI16(ptr: number, value: number, offset?: number): void;
    writeU16(ptr: number, value: number, offset?: number): void;
    writeI32(ptr: number, value: number, offset?: number): void;
    writeU32(ptr: number, value: number, offset?: number): void;
    writeI64(ptr: number, value: number | bigint, offset?: number): void;
    writeU64(ptr: number, value: number | bigint, offset?: number): void;
    writeF32(ptr: number, value: number, offset?: number): void;
    writeF64(ptr: number, value: number, offset?: number): void;
    writeBool(ptr: number, value: boolean, offset?: number): void;
    writePtr(ptr: number, value: number, offset?: number): void;
    copy(dst: number, src: number, len: number): void;
    zero(ptr: number, len: number): void;
    cast<T = unknown>(ptr: number, descriptor: unknown): T;
    castArray<T = unknown>(ptr: number, len: number, descriptor: unknown): T[];
    allocArray<T = unknown>(len: number, descriptor: unknown): T[];
    newStruct<T = unknown>(descriptor: unknown, init?: Record<string, unknown>): T;
    layout(descriptor: unknown): { size: number; align: number; fields: unknown[] };
    registerStruct(name: string, descriptor: unknown): unknown;
    ref(value: unknown): number;
    addrOf(value: unknown): number;
    keepAlive<T>(value: T): T;
    ptrOf(value: unknown): number;
    sig(signature: string): unknown;
    call(fnPtr: number, signature: unknown, ...args: unknown[]): unknown;
    bind(fnPtr: number, signature: string): (...args: unknown[]) => unknown;
    fnPtrOf(fn: unknown): number;
    resolveSymbol(name: string, lib?: string): number;
}

/** Tachyon engine raw-memory and C-ABI interop namespace (global alias of `"tachyon:unsafe"`). */
declare var tachyonUnsafe: TachyonUnsafe;
