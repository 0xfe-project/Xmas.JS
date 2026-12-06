import { fetch as moduleFetch, Headers as ModuleHeaders, Response as ModuleResponse, FormData as ModuleFormData, File as ModuleFile } from "node:fetch";
import * as bareFetch from "fetch";
import { Blob as ModuleBlob } from "node:blob";
import { Blob as BareBlob } from "blob";
import { AbortController as ModuleAbortController, AbortSignal as ModuleAbortSignal } from "node:abort";
import * as bareAbort from "abort";
import {
    ReadableStream as WebReadableStream,
    ReadableStreamDefaultController,
    ReadableByteStreamController,
    TransformStream as WebTransformStream,
    TransformStreamDefaultController,
    WritableStream as WebWritableStream,
    WritableStreamDefaultController,
    CountQueuingStrategy as WebCount,
} from "node:stream/web";
import * as bareStreamWeb from "stream/web";

// ---- modules are the globals
const sameFetch: typeof fetch = moduleFetch;
const sameHeaders: typeof Headers = ModuleHeaders;
const sameBareResponse: typeof Response = bareFetch.Response;
const sameBlob: typeof Blob = ModuleBlob;
const sameBareBlob: typeof Blob = BareBlob;
const sameController: typeof AbortController = ModuleAbortController;
const sameSignal: typeof AbortSignal = bareAbort.AbortSignal;
const sameReadable: typeof ReadableStream = bareStreamWeb.ReadableStream;
void [sameFetch, sameHeaders, sameBareResponse, sameBlob, sameBareBlob, sameController, sameSignal, sameReadable, ModuleAbortSignal];

// @ts-expect-error node:fetch does not export WebSocket
import { WebSocket as NoWebSocket } from "node:fetch";
// @ts-expect-error node:blob exports Blob only
import { File as NoFile } from "node:blob";
// @ts-expect-error node:abort does not export AbortError
import { AbortError } from "node:abort";
// @ts-expect-error node:stream/web does not export TextEncoderStream
import { TextEncoderStream } from "node:stream/web";
void [NoWebSocket, NoFile, AbortError, TextEncoderStream];

// ---- fetch
async function http(): Promise<void> {
    const controller = new AbortController();
    const headers = new Headers({ accept: "application/json" });
    headers.append("x-one", "1");
    for (const [name, value] of headers) void (name.length + value.length);
    const cookies: string[] = headers.getSetCookie();

    const response = await fetch(new URL("https://example.com/api"), {
        method: "POST",
        headers: [["content-type", "application/json"]],
        body: JSON.stringify({ hello: "world" }),
        signal: AbortSignal.any([controller.signal, AbortSignal.timeout(5000)]),
        redirect: "manual",
    });
    const ok: boolean = response.ok;
    const data = await response.json<{ hello: string }>();
    const hello: string = data.hello;
    const unknownJson: unknown = await response.clone().json();
    const type: "default" = response.type;

    const body = response.body;
    if (body) {
        for await (const chunk of body) {
            const n: number = chunk.byteLength;
            void n;
        }
    }

    // @ts-expect-error a ReadableStream request body is not supported
    await fetch("https://example.com", { method: "POST", body: new ReadableStream<Uint8Array<ArrayBuffer>>() });
    // @ts-expect-error RequestInit has no `mode`
    await fetch("https://example.com", { mode: "cors" });

    const request = new Request("https://example.com", { method: "PUT", body: new URLSearchParams({ a: "1" }) });
    const signal: AbortSignal | null = request.signal;
    const text: string = await request.text();

    const form = new ModuleFormData();
    form.append("file", new ModuleFile(["hi"], "hi.txt", { type: "text/plain" }));
    form.append("field", "value");
    const entry: FormDataEntryValue | null = form.get("file");
    await fetch("https://example.com/upload", { method: "POST", body: form });

    const created = new Response(new ReadableStream({ start(c) { c.enqueue(new TextEncoder().encode("x")); c.close(); } }), { status: 201 });
    const json = Response.json({ ok: true }, { headers: { "x-a": "b" } });
    const redirect = ModuleResponse.redirect("https://example.com", 307);
    const failed = Response.error();
    void [cookies, ok, hello, unknownJson, type, signal, text, entry, created, json, redirect, failed];
}
void http;

// ---- Blob / File
async function blobs(): Promise<void> {
    const blob = new Blob(["a", new Uint8Array([1, 2]), new ArrayBuffer(2)], { type: "Text/Plain" });
    const part: Blob = blob.slice(0, 2, "text/plain");
    const bytes: Uint8Array = await blob.bytes();
    const text: string = await part.text();
    const file = new File([blob], "a.txt", { lastModified: 0 });
    const name: string = file.name;
    // @ts-expect-error Blob#stream() is not implemented
    blob.stream();
    void [bytes, text, name];
}
void blobs;

// ---- URL
const url = new URL("/path?x=1", "https://example.com");
url.searchParams.append("y", "2");
const href: string = url.href;
const parsed: URL | null = URL.parse("not a url");
const can: boolean = URL.canParse("https://example.com");
const params = new URLSearchParams("a=1&b=2");
for (const [key, value] of params) void (key + value);
const size: number = params.size;
void [href, parsed, can, size];

// ---- text
const encoded: Uint8Array = new TextEncoder().encode("héllo");
const decoded: string = new TextDecoder("utf-8", { fatal: false }).decode(encoded);
const result = new TextEncoder().encodeInto("abc", new Uint8Array(8));
const written: number = result.written;
void [decoded, written];

// ---- events and abort
const target = new EventTarget();
target.addEventListener("ping", (event) => { const t: string = event.type; void t; }, { once: true });
// @ts-expect-error an object listener is ignored by the runtime, so it is not accepted
target.addEventListener("ping", { handleEvent() {} });
const dispatched: boolean = target.dispatchEvent(new CustomEvent("ping", { detail: 42 }));
const custom = new CustomEvent<{ id: number }>("data", { detail: { id: 1 } });
const id: number = custom.detail.id;
const controller = new ModuleAbortController();
controller.signal.addEventListener("abort", () => {});
controller.signal.onabort = function () { void this.aborted; };
controller.abort(new Error("stop"));
const reason: unknown = controller.signal.reason;
controller.signal.throwIfAborted();
void [dispatched, id, reason];

// ---- errors, clone, base64
const domError = new DOMException("gone", "AbortError");
const code: number = domError.code;
const abortErr: 20 = DOMException.ABORT_ERR;
const quota = new QuotaExceededError("full");
const isDom: DOMException = quota;
const copy = structuredClone({ a: new Map([[1, new Date()]]) });
const map: Map<number, Date> = copy.a;
const b64: string = btoa("hello");
const plain: string = atob(b64);
void [code, abortErr, isDom, map, plain];

// ---- streams
async function streams(): Promise<void> {
    const readable = new ReadableStream<string>({
        start(controller) {
            controller.enqueue("a");
        },
        pull(controller) {
            controller.close();
        },
    }, new CountQueuingStrategy({ highWaterMark: 4 }));
    const upper = new TransformStream<string, string>({
        transform(chunk, controller) {
            controller.enqueue(chunk.toUpperCase());
        },
    });
    const chunks: string[] = [];
    const sink = new WritableStream<string>({
        start(controller) {
            void controller.signal;
        },
        write(chunk) {
            chunks.push(chunk);
        },
    });
    await readable.pipeThrough(upper).pipeTo(sink, { preventClose: false });

    const [left, right] = new WebReadableStream<number>().tee();
    const reader = left.getReader();
    const first = await reader.read();
    if (!first.done) { const n: number = first.value; void n; }
    reader.releaseLock();
    await right.cancel();

    const bytes = new ReadableStream({ type: "byte", start(c) { c.enqueue(new Uint8Array([1])); c.close(); } });
    const byob = bytes.getReader({ mode: "byob" });
    const filled = await byob.read(new Uint8Array(16));
    const view: Uint8Array | undefined = filled.value;

    const writer = new WebWritableStream<Uint8Array>({}, new ByteLengthQueuingStrategy({ highWaterMark: 1024 })).getWriter();
    await writer.ready;
    await writer.write(new Uint8Array(4));
    await writer.close();

    const t = new WebTransformStream();
    const isWritable: WritableStream = t.writable;
    const count = new WebCount();

    const isController = (value: unknown): boolean =>
        value instanceof ReadableStreamDefaultController ||
        value instanceof ReadableByteStreamController ||
        value instanceof WritableStreamDefaultController ||
        value instanceof TransformStreamDefaultController;

    const specBytes = new ReadableStream({ type: "bytes" });
    // @ts-expect-error invalid stream type
    new ReadableStream({ type: "other" });
    // @ts-expect-error ReadableStream.from is not implemented
    ReadableStream.from([1, 2, 3]);
    void [specBytes, view, isWritable, count, isController];
}
void streams;

// Worker and blob URLs.
const workerUrl: string = URL.createObjectURL(new Blob(["self.onmessage = () => postMessage(1);"], { type: "text/javascript" }));
const worker = new Worker(workerUrl, { name: "w" });
worker.onmessage = (event: MessageEvent<number>) => void event.data;
worker.onerror = (event: ErrorEvent) => void event.message;
worker.addEventListener("close", () => undefined);
worker.postMessage({ a: 1 });
worker.unref().ref();
worker.terminate();
URL.revokeObjectURL(workerUrl);

// @ts-expect-error controllers are not globals
void globalThis.ReadableStreamDefaultController;

// @ts-expect-error globalThis has no navigator
void navigator;
// @ts-expect-error globalThis has no self
void self;

export {};
