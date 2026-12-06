// Usage test for the platform group: websocket, server, sockets, wasm, temporal, perf_hooks,
// console, timers, crypto, and their globals.
import { serve, type ServerEntry, type Server } from "xmas:server";
import { upgradeWebSocket, WebSocket as WS } from "xmas:websocket";
import { connect, listen, UDPSocket } from "cloudflare:sockets";
import socketsDefault, { connect as connect2 } from "sockets";
import { WebAssembly as Wasm } from "node:wasm";
import wasmDefault from "wasm";
import { Temporal as T } from "node:temporal";
import temporalDefault from "temporal";
import { performance as perf, PerformanceObserver as PO, PerformanceMark, constants } from "node:perf_hooks";
import perfDefault from "perf_hooks";
import nodeConsole, { log } from "node:console";
import bareConsole from "console";
import { setTimeout as st, clearTimeout as ct } from "node:timers";
import { setImmediate as si } from "timers";
import { setTimeout as sleep, setInterval as every, scheduler } from "node:timers/promises";
import { setImmediate as nextTick } from "timers/promises";
import cryptoDefault, { createHash, createHmac, createCipheriv, createDecipheriv, randomBytes, randomUUID, randomInt, timingSafeEqual, hash, getCiphers, webcrypto, getRandomValues, randomFillSync, subtle } from "node:crypto";
import { createHash as createHash2 } from "crypto";

// ---- globals: timers
const handle: XmasTimeout = setTimeout((a: number, b: string) => void [a, b], 10, 1, "x");
clearTimeout(handle);
clearTimeout(+handle);
clearTimeout(null);
clearInterval(setInterval(() => {}, 5));
const imm: XmasImmediate = setImmediate(() => {});
clearImmediate(imm);
queueMicrotask(() => {});
const refd: boolean = setTimeout(() => {}, 1).unref().ref().refresh().hasRef();
handle.close();
// @ts-expect-error: an Immediate has no refresh()
imm.refresh();
const h2: XmasTimeout = st(() => {}, 1);
ct(h2);
si(() => {});

// ---- timers/promises
async function timersPromises(signal: AbortSignal) {
    const v: string = await sleep(10, "done", { signal, ref: false });
    await nextTick();
    await scheduler.wait(5);
    await scheduler.yield();
    for await (const tick of every(100, 1)) {
        const n: number = tick;
        break;
    }
    return v;
}

// ---- console
console.log("x %d", 1);
console.dir({ a: 1 }, { depth: 2 });
console.time("t");
console.timeEnd("t");
console.assert(true, "never");
log("named");
nodeConsole.warn("w");
bareConsole.error("e");
// @ts-expect-error: console.table is not implemented
console.table([]);
const ie: Error = new InternalError("x");

// ---- crypto
const digest: string = createHash("sha256").update("abc").digest("hex");
const raw: Buffer = createHmac("sha1", "key").update(new Uint8Array(3)).digest();
const one: string = hash("md5", "x", "hex");
const key = randomBytes(32);
const iv = randomBytes(12);
const cipher = createCipheriv("aes-256-gcm", key, iv);
cipher.update("secret");
const sealed: Buffer = cipher.final();
const tag: Buffer = cipher.getAuthTag();
const plain: string = createDecipheriv("aes-256-gcm", key, iv).setAuthTag(tag).update(sealed).length === 0 ? "" : "";
const ciphers: string[] = getCiphers();
const uuid: string = randomUUID();
const dice: number = randomInt(1, 7);
const same: boolean = timingSafeEqual(new Uint8Array(1), new Uint8Array(1));
const u32: Uint32Array = getRandomValues(new Uint32Array(4));
randomFillSync(new Uint8Array(8));
webcrypto.getRandomValues(new Uint8Array(4));
cryptoDefault.createHash("sha512");
createHash2("sha1");
// @ts-expect-error: only aes-256-gcm is implemented
createCipheriv("aes-128-cbc", key, iv);
const sha: Promise<ArrayBuffer> = webcrypto.subtle.digest("SHA-256", new Uint8Array(3));
const sameSubtle: boolean = subtle === crypto.subtle;
// globals
crypto.getRandomValues(new Uint8Array(16));
crypto.randomUUID();
crypto.createHash("md5").update("x").digest("base64");
crypto.subtle.digest({ name: "sha-1" }, new DataView(new ArrayBuffer(4)));
const isCrypto: boolean = crypto instanceof Object && webcrypto.subtle instanceof Object;
async function hmac(): Promise<boolean> {
    const k: CryptoKey = await crypto.subtle.importKey("raw", new Uint8Array(4), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]);
    const sig: ArrayBuffer = await crypto.subtle.sign("HMAC", k, new Uint8Array(1));
    const jwk: JsonWebKey = await crypto.subtle.exportKey("jwk", k);
    return crypto.subtle.verify("HMAC", k, sig, new Uint8Array(1));
}
// @ts-expect-error: digest needs data
crypto.subtle.digest("SHA-256");
// @ts-expect-error: SubtleCrypto is not constructible
new SubtleCrypto();
// @ts-expect-error: Crypto is not constructible
new Crypto();

// ---- performance
const mark: PerformanceMark = performance.mark("a", { detail: 1 });
performance.measure("a-to-now", "a");
performance.measure("opts", { start: 0, duration: 5 });
const now: number = perf.now() + performance.timeOrigin;
perfDefault.performance.now();
const obs = new PerformanceObserver((list, observer) => {
    for (const entry of list.getEntriesByType("mark")) void entry.startTime;
    observer.disconnect();
});
obs.observe({ entryTypes: ["mark", "measure"] });
new PO(() => {}).observe({ type: "mark", buffered: true });
const gcMajor: 4 = constants.NODE_PERFORMANCE_GC_MAJOR;
// @ts-expect-error: PerformanceMark is not a global value
new globalThis.PerformanceMark("x");

// ---- websocket + server
export default {
    fetch(request, server, ctx) {
        if (request.headers.get("upgrade") === "websocket") {
            const { socket, response } = upgradeWebSocket(request);
            socket.onmessage = (event) => {
                if (typeof event.data === "string") socket.send("echo: " + event.data);
                else socket.send(new Uint8Array(event.data));
            };
            socket.addEventListener("close", (event) => console.log(event.code, event.wasClean));
            const isWs: boolean = socket instanceof WebSocket && socket instanceof WS;
            return response;
        }
        ctx.waitUntil(Promise.resolve());
        const ip = server.requestIP(request);
        return new Response("hello " + (ip ? ip.address : "?"));
    },
} satisfies ServerEntry;

function registerServer(): Server {
    return serve({
        fetch(request, server) {
            if (server.upgrade(request, { data: { user: "a" } })) return undefined;
            return new Response("no");
        },
        websocket: {
            message(ws, message) {
                ws.send(typeof message === "string" ? message : new Uint8Array(message));
            },
            close(ws, code: number, reason: string) {
                void [ws.data, code, reason];
            },
        },
    });
}
const clientSocket: WebSocket = new WebSocket("wss://example.com");
const clientReadyState: 0 | 1 | 2 | 3 = clientSocket.readyState;
const openState: 1 = WebSocket.OPEN;
void [clientReadyState, openState];

// ---- sockets
async function useSockets() {
    const socket = connect({ hostname: "example.com", port: 80 });
    const info = await socket.opened;
    const writer = socket.writable.getWriter();
    await writer.write(new TextEncoder().encode("GET / HTTP/1.0\r\n\r\n"));
    const reader = socket.readable.getReader();
    const chunk = await reader.read();
    await socket.close();
    connect2({ path: "/tmp/sock" });
    const server = listen({ hostname: "127.0.0.1", port: 0 });
    const accepted = await server.accept();
    if (accepted) await accepted.close();
    const udp = new UDPSocket({ remoteAddress: "1.1.1.1", remotePort: 53 });
    const bound = await udp.opened;
    socketsDefault.connect({ hostname: "a", port: 1 });
    // @ts-expect-error: the "host:port" string form is not accepted
    connect("example.com:80");
    return [info.remoteAddress, chunk.done, bound.localPort];
}

// ---- wasm
async function useWasm(bytes: Uint8Array) {
    const valid: boolean = WebAssembly.validate(bytes);
    const { instance } = await WebAssembly.instantiate(bytes, { env: { log: (n: number) => console.log(n) } });
    const add = instance.exports.add as (a: number, b: number) => number;
    const mod = await Wasm.compile(bytes);
    const inst: WebAssembly.Instance = await wasmDefault.instantiate(mod);
    const instWithImports: WebAssembly.Instance = await wasmDefault.instantiate(mod, {});
    const memory = new WebAssembly.Memory({ initial: 1, maximum: 2 });
    const old: number = memory.grow(1);
    // @ts-expect-error: imports must be functions
    new WebAssembly.Instance(mod, { env: { memory } });
    return [valid, add(1, 2), inst, instWithImports, old];
}

// ---- temporal
const today: Temporal.PlainDate = T.Now.plainDateISO();
const later = temporalDefault.PlainDate.from("2026-01-01").add({ days: 1 });

// @ts-expect-error: node:crypto has no createSign
import { createSign } from "node:crypto";
