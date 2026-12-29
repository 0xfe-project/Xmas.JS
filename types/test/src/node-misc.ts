import path, { join, resolve, posix, win32, type ParsedPath, type PlatformPath } from "node:path";
import * as barePath from "path";
import win32Default, { sep as win32Sep } from "node:path/win32";
import posixPath from "path/posix";
import os, { EOL, cpus, networkInterfaces, userInfo, constants, version } from "node:os";
import bareOs from "os";
import url, { URL as NodeURL, fileURLToPath, pathToFileURL, urlToHttpOptions, domainToASCII, format as formatUrl } from "node:url";
import { URLSearchParams as BareURLSearchParams } from "url";
import querystring, { parse as qsParse, stringify as qsStringify, type ParsedUrlQuery } from "node:querystring";
import { escape as qsEscape } from "querystring";
import { StringDecoder } from "node:string_decoder";
import string_decoder from "string_decoder";
import dc, { channel, tracingChannel, subscribe, hasSubscribers, type Channel } from "node:diagnostics_channel";
import { AsyncLocalStorage, AsyncResource, createHook, executionAsyncId } from "node:async_hooks";
import async_hooks from "async_hooks";
import tty, { isatty, WriteStream, ReadStream } from "node:tty";

// path
const joined: string = join("a", "b", "../c");
const absolute: string = resolve("x");
const parsed: ParsedPath = path.parse("/home/user/file.txt");
const ext: string = parsed.ext;
const formatted: string = path.format({ dir: "/tmp", name: "a", ext: ".js" });
const flavours: PlatformPath[] = [posix, win32, win32Default, posixPath, path.win32.posix];
const glob: boolean = path.matchesGlob("src/a.ts", "src/**/*.ts");
const bareBase: string = barePath.basename("/a/b.txt", ".txt");
const backslash: "\\" = win32Sep;
// @ts-expect-error node:path has no `cwd`
path.cwd();

// os
const eol: string = EOL;
const osVer: string = version() + os.version() + bareOs.version();
void osVer;
const threads: number = cpus().length;
for (const [name, entries] of Object.entries(networkInterfaces())) {
    for (const entry of entries) {
        const scope: number | undefined = entry.family === "IPv6" ? entry.scopeid : undefined;
        void name, scope, entry.mac?.toUpperCase();
    }
}
const user = userInfo();
const shell: string | null = user.shell;
const sigterm: number | undefined = constants.signals["SIGTERM"];
const devNull: string = os.devNull;
const total: number = bareOs.totalmem();
// @ts-expect-error devNull is on the module object, not a named export
import { devNull as noDevNull } from "node:os";
// @ts-expect-error os.getPriority is not provided
os.getPriority();

// url
const fileUrl: NodeURL = pathToFileURL("/tmp/a b.txt");
const filePath: string = fileURLToPath(fileUrl);
const filePath2: string = fileURLToPath("file:///etc/hosts");
const options = urlToHttpOptions(new URL("http://user:pw@[::1]:8080/p?q=1"));
const port: number | undefined = options.port;
const auth: string | undefined = options.auth;
const params = new BareURLSearchParams("a=1&b=2");
const ascii: string = domainToASCII("münchen.de");
const serialized: string = formatUrl(new url.URL("https://example.com"));
// @ts-expect-error legacy url.parse is not provided
import { parse as legacyParse } from "node:url";

// querystring
const query: ParsedUrlQuery = qsParse("a=1&a=2&b=x+y", "&", "=", { maxKeys: 10 });
const a: string | string[] | undefined = query["a"];
const qs: string = qsStringify({ a: [1, 2], b: "x y", c: null }, ";", ":");
const escaped: string = qsEscape("a b");
const decoded: string = querystring.decode("a+b");
// @ts-expect-error decode is on the module object only
import { decode as noDecode } from "node:querystring";

// string_decoder
const decoder = new StringDecoder("utf-8");
const part1: string = decoder.write(Buffer.from([0xe2, 0x82]));
const part2: string = decoder.end(new Uint8Array([0xac]));
const encodingName: string = decoder.encoding;
const decoder2 = new string_decoder.StringDecoder();

// diagnostics_channel
const ch: Channel = channel("my-lib:request");
subscribe("my-lib:request", (message, name) => void [message, name]);
if (hasSubscribers("my-lib:request")) ch.publish({ url: "/" });
const traced = tracingChannel("my-lib:op");
const sum: number = traced.traceSync((x: number, y: number) => x + y, {}, undefined, 1, 2);
const later: Promise<string> = traced.tracePromise(async () => "done");
const unsubscribed: boolean = dc.unsubscribe("my-lib:request", () => {});

// async_hooks
const als = new AsyncLocalStorage<{ requestId: string }>();
const id: string | undefined = als.run({ requestId: "r1" }, () => als.getStore()?.requestId);
const bound = als.run({ requestId: "r2" }, () => als.bind((n: number) => n * 2));
const doubled: number = bound(21);
const hook = createHook({ init() {} });
hook.enable();
const zero: number = executionAsyncId();
const resource = new AsyncResource("job");
const ran: string = resource.runInAsyncScope((s: string) => s.toUpperCase(), undefined, "x");
const asyncIdFromDefault: number = async_hooks.triggerAsyncId();

// tty
const terminal: boolean = isatty(1);
const out = new WriteStream(1);
const size: [number, number] = out.getWindowSize();
out.cursorTo(0).clearLine(2).write("hello\n");
const colours: boolean = out.hasColors(256);
const input = new tty.ReadStream(0);
input.setRawMode(true);
const raw: boolean = input.isRaw;
out.addEventListener("resize", () => {});
// @ts-expect-error tty streams are EventTargets, not EventEmitters
out.on("resize", () => {});
// @ts-expect-error ReadStream does not read
input.read();
const rs: ReadStream = input;

export {};
