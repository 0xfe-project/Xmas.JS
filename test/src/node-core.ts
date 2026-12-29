import { Buffer as ModuleBuffer, Blob as ModuleBlob, isUtf8, isAscii } from "node:buffer";
import bufferDefault from "buffer";
import EventEmitterDefault, { EventEmitter, once, on, errorMonitor, addAbortListener, getEventListeners } from "node:events";
import { EventEmitter as BareEventEmitter } from "events";
import processDefault, { argv, cpuUsage, env, hrtime, memoryUsage, platform, stdout, cwd } from "node:process";
import { nextTick } from "process";
import util, { format, inspect, promisify, styleText, parseArgs, types, TextDecoder as UtilTextDecoder, TextEncoder as UtilTextEncoder } from "node:util";
import { isDeepStrictEqual, TextDecoder as BareUtilTextDecoder, TextEncoder as BareUtilTextEncoder } from "util";
import * as utilTypes from "node:util/types";
import utilTypesDefault from "util/types";
import assert, { strictEqual, AssertionError, rejects } from "node:assert";
import strictAssert from "node:assert/strict";
import { deepStrictEqual } from "assert/strict";
import bareAssert from "assert";
import { createRequire, builtinModules, isBuiltin } from "node:module";
import moduleDefault from "module";

// --- buffer ---------------------------------------------------------------------------------
const b1: Buffer = Buffer.from("hello", "utf8");
const b2: Buffer = ModuleBuffer.alloc(4, 0);
const b3 = bufferDefault.Buffer.concat([b1, b2]);
const hex: string = b3.toString("hex");
const part: Buffer = b3.subarray(0, 2);
const cmp: -1 | 0 | 1 = Buffer.compare(b1, b2);
const json = b1.toJSON();
const t: "Buffer" = json.type;
const u: boolean = isUtf8(b1) && isAscii("abc");
const blob: Blob = new ModuleBlob(["x"]);
const enc: BufferEncoding = "base64";
const fromString: Buffer = Buffer.fromString("aGk=", enc);
const isBuf: boolean = Buffer.isBuffer(fromString);
// @ts-expect-error -- Buffer has no readUInt32LE in Xmas.JS
b1.readUInt32LE(0);
// @ts-expect-error -- not an encoding Buffer accepts
Buffer.from("x", "utf32");

// --- events ---------------------------------------------------------------------------------
class Job extends EventEmitter {
    run(): void {
        this.emit("done", 42);
    }
}
const job = new Job();
job.on("done", (value: number) => void value).once("done", () => {});
const sameClass: typeof EventEmitter = EventEmitterDefault;
const globalClass: typeof EventEmitter = globalThis.EventEmitter;
const bare: EventEmitter = new BareEventEmitter();
async function events(): Promise<void> {
    const [value] = await once(job, "done");
    for await (const args of on(job, "done")) {
        if (args.length > 0) break;
    }
    const controller = new AbortController();
    using _listener = addAbortListener(controller.signal, (event) => void event.type);
    void value;
}
const monitor: symbol = errorMonitor;
const fns = getEventListeners(job, "done");
const maxBefore: number = job.setMaxListeners(Infinity).getMaxListeners();
job.prependOnceListener("done", (value: number) => void value);
const raw = job.rawListeners("done");
void [maxBefore, raw];
// @ts-expect-error -- EventEmitter has no rawOnce helper
job.rawOnce;

// --- process --------------------------------------------------------------------------------
const home: string | undefined = process.env.HOME;
env.FOO = "bar";
const [seconds, nanos] = hrtime();
const big: bigint = process.hrtime.bigint();
const heap: number = memoryUsage().heapUsed;
const cpu = cpuUsage();
const cpuDelta: number = process.cpuUsage(cpu).user + processDefault.cpuUsage().system;
void cpuDelta;
const plat: "linux" | "darwin" | "win32" | string = platform;
stdout.write("hello\n");
process.stderr.write(Buffer.from("err\n"), "utf8", () => {});
nextTick((a: number, b: string) => void [a, b], 1, "x");
process.on("exit", (code) => {
    const n: number = code;
    void n;
});
const dir: string = cwd();
const same: boolean = processDefault === process && argv === process.argv;
const xmasVersion: string = process.versions.xmas;
const stdinStream = import("node:process").then((m) => m.stdin);
void stdinStream;
// @ts-expect-error -- process.exit returns never; the code must be a number or string
process.exit({});

// --- util -----------------------------------------------------------------------------------
const formatted: string = format("%s is %d", "x", 1);
const shown: string = inspect({ a: 1 }, { colors: true });
const custom: symbol = inspect.custom;
const readFileP = promisify((path: string, cb: (error: Error | null, data: string) => void) => cb(null, path));
const p: Promise<string> = readFileP("x");
const styled: string = styleText(["bold", "red"], "hi");
const parsed = parseArgs({ args: ["--name", "x"], options: { name: { type: "string" } } });
const positionals: string[] = parsed.positionals;
const isDate: boolean = types.isDate(new Date()) && util.types.isMap(new Map());
const deep: boolean = isDeepStrictEqual({ a: 1 }, { a: 1 });
const isU8: boolean = utilTypes.isUint8Array(b1) && utilTypesDefault.isProxy({}) === false;
const globalUtil: typeof util = globalThis.util;
const sameTextDecoder: typeof globalThis.TextDecoder = UtilTextDecoder;
const sameTextEncoder: typeof globalThis.TextEncoder = UtilTextEncoder;
const sameBareTextDecoder: typeof globalThis.TextDecoder = BareUtilTextDecoder;
const sameBareTextEncoder: typeof globalThis.TextEncoder = BareUtilTextEncoder;
const sameDefaultTextDecoder: typeof globalThis.TextDecoder = util.TextDecoder;
const sameDefaultTextEncoder: typeof globalThis.TextEncoder = util.TextEncoder;
void [sameTextDecoder, sameTextEncoder, sameBareTextDecoder, sameBareTextEncoder, sameDefaultTextDecoder, sameDefaultTextEncoder];
// @ts-expect-error -- styleText rejects unknown styles
styleText("sparkly", "x");

// --- assert ---------------------------------------------------------------------------------
function checks(value: string | number): void {
    assert(value !== undefined);
    strictEqual(typeof value, "string");
    assert.deepStrictEqual({ a: 1 }, { a: 1 });
    strictAssert.equal(1, 1);
    deepStrictEqual([1], [1]);
    bareAssert.throws(() => {
        throw new AssertionError({ message: "x" });
    }, AssertionError);
    globalThis.assert.ok(true);
}
const rejection: Promise<void> = rejects(Promise.reject(new Error("x")), /x/);
// @ts-expect-error -- node:assert has no partialDeepStrictEqual here
assert.partialDeepStrictEqual({}, {});

// --- module ---------------------------------------------------------------------------------
const req = createRequire("file:///app/main.js");
const path: string = req.resolve("./node-core.ts");
const builtins: string[] = builtinModules;
const isFs: boolean = isBuiltin("node:fs") && moduleDefault.isBuiltin("fs");
// @ts-expect-error -- node:module has no register() in Xmas.JS
moduleDefault.register("x");
const sharedCache: boolean = req.cache === moduleDefault._cache && moduleDefault.Module === moduleDefault;

// --- globals --------------------------------------------------------------------------------
const g: typeof globalThis = global;
const fileName: string = __filename;
const dirName: string = __dirname;
const lodash: unknown = require("lodash");
module.exports = { a: 1 };
const resolved: string = require.resolve("x");
delete require.cache[resolved];
const cachedExports: unknown = require.cache[resolved]?.exports;
const isMain: boolean = require.main === module && module.loaded && module.children.length >= 0;

export {
    b1, b2, b3, hex, part, cmp, t, u, blob, fromString, isBuf, sameClass, globalClass, bare, events, monitor, fns,
    home, seconds, nanos, big, heap, plat, dir, same, xmasVersion, formatted, shown, custom, p, styled,
    positionals, isDate, deep, isU8, globalUtil, checks, rejection, path, builtins, isFs, g, fileName, dirName,
    lodash,
};
