// Usage test for the io group: fs, stream, zlib, child_process, readline. Type-checked only.
import * as fs from "node:fs";
import fsDefault, { readFileSync, statSync, Stats, Dirent, constants as fsConstants } from "fs";
import * as fsp from "node:fs/promises";
import fspDefault from "fs/promises";
import { Readable, Writable, Transform, PassThrough, Duplex, pipeline, finished } from "node:stream";
import streamDefault from "stream";
import { pipeline as pipelineP } from "node:stream/promises";
import * as streamPromises from "stream/promises";
import * as zlib from "node:zlib";
import zlibDefault from "zlib";
import { spawn, exec, execSync, spawnSync, ChildProcess } from "node:child_process";
import cp from "child_process";
import { createInterface, Interface } from "node:readline";
import readlineDefault from "readline";
import * as rlp from "node:readline/promises";
import rlpDefault from "readline/promises";

async function useFs(): Promise<void> {
    const text: string = await fsp.readFile("/etc/hostname", "utf8");
    const bytes: Buffer = await fs.readFile("/etc/hostname");
    await fsp.writeFile("/tmp/x", text + bytes.length);
    fs.readFile("/etc/hostname", "utf8", (error, value: string) => { if (error) console.log(error.code); else console.log(value); });
    const entries: fs.Dirent[] = await fs.readdir("/tmp", { withFileTypes: true });
    const names: string[] = fs.readdirSync("/tmp");
    const st: Stats = statSync("/tmp");
    const maybe: Stats | undefined = fs.lstatSync("/nope", { throwIfNoEntry: false });
    const isDir: boolean = st.isDirectory() && entries.every((e: Dirent) => e.isFile());
    const raw: Buffer = readFileSync("/tmp/x");
    const str: string = fsDefault.readFileSync(new URL("file:///tmp/x"), { encoding: "utf8" });
    const fd: number = fs.openSync("/tmp/x", "r");
    const got: number = fs.readSync(fd, Buffer.alloc(16), { position: 0 });
    fs.closeSync(fd);
    const handle = await fsp.open("/tmp/x", "r+");
    const { bytesRead } = await handle.read(new Uint8Array(4), 0, 4, 0);
    await handle.close();
    const dir = await fs.opendir("/tmp");
    for await (const entry of dir) console.log(entry.name, entry.parentPath);
    const watcher = fs.watch("/tmp", { interval: 250 }, (kind, name) => console.log(kind, name));
    watcher.unref().close();
    const exists: boolean = await fspDefault.exists("/tmp");
    const viaPromises: string = await fs.promises.readFile("/tmp/x", { encoding: "utf8" });
    const handleCtor = fs.promises.FileHandle;
    const mode: number = fsConstants.R_OK | fs.constants.W_OK;
    fs.accessSync("/tmp", "rw");
    fs.createReadStream("/tmp/x").pipe(fs.createWriteStream("/tmp/y", { flags: "a" }));
    console.log(names, maybe, isDir, raw, str, got, bytesRead, exists, viaPromises, handleCtor, mode);

    // @ts-expect-error fs/promises has no utimes in Xmas.JS
    fsp.utimes;
    // @ts-expect-error fs has no readFileSync-style fsyncSync export
    fs.fsyncSync;
    // @ts-expect-error fs.exists is promise-only: no callback form
    fs.exists("/tmp", (yes: boolean) => yes);
    // @ts-expect-error FileHandle is not a named export of fs/promises
    fsp.FileHandle;
    // @ts-expect-error the module object is only the default export
    fsp.promises;
}

async function useStream(): Promise<void> {
    const source = Readable.from(["a", "b", "c"]);
    const upper = new Transform({
        transform(chunk, _encoding, callback) { callback(null, String(chunk).toUpperCase()); },
    });
    const sink = new Writable({
        write(chunk, _encoding, callback) { console.log(chunk); callback(); },
    });
    await pipeline(source, upper, sink);
    pipeline([Readable.from([1]), new PassThrough(), new Writable()], (error) => console.log(error));
    await pipelineP(Readable.from(["x"]), new PassThrough({ objectMode: true }), new Writable({ objectMode: true }));
    await streamPromises.finished(sink);
    finished(source, (error) => { if (error) throw error; });
    const r = new Readable({ read() { this.push("hi"); this.push(null); } });
    for await (const chunk of r) console.log(chunk);
    const all: unknown[] = await new Readable({ read() { this.push(null); } }).toArray();
    const d = new Duplex({ read() {}, write(_c, _e, cb) { cb(); } });
    d.write("x");
    d.end();
    const n: number = streamDefault.getDefaultHighWaterMark(false) + r.readableLength();
    const g: number = stream.getDefaultHighWaterMark(true);
    console.log(all, n, g, new stream.PassThrough());

    // @ts-expect-error node:stream has no compose
    streamDefault.compose;
    // @ts-expect-error Writable has no destroy in Xmas.JS
    sink.destroy();
    // @ts-expect-error Readable.toWeb is not there
    Readable.toWeb;
}

function useZlib(): void {
    const packed: Buffer = zlib.gzipSync("hello", { level: 9 });
    const plain: string = zlib.gunzipSync(packed).toString();
    zlibDefault.brotliCompress(Buffer.from(plain), (error, result) => { if (!error) console.log(result.length); });
    zlib.deflate(new Uint8Array(4), { level: 1 }, (_e, out: Buffer) => console.log(out));
    const z: Buffer = zlib.zstdDecompressSync(zlib.zstdCompressSync("data"));
    const t: Transform = zlib.createZstdDecompress();
    const gz: Transform = zlib.createGzip({ level: 9, highWaterMark: 1024, chunkSize: 512 });
    const guz: Transform = zlib.createGunzip({ maxOutputLength: 4096 });
    const df: Transform = zlib.createDeflate({ level: 1 });
    const inf: Transform = zlib.createInflate();
    const dfr: Transform = zlib.createDeflateRaw();
    const infr: Transform = zlib.createInflateRaw();
    const uz: Transform = zlib.createUnzip();
    const brc: Transform = zlib.createBrotliCompress({ level: 4, highWaterMark: 2048 });
    const brd: Transform = zlib.createBrotliDecompress({ maxOutputLength: 8192 });
    const gzDef: Transform = zlibDefault.createGunzip();
    const crc: number = zlib.crc32("abc", 0);
    const best: 9 = zlib.constants.Z_BEST_COMPRESSION;
    console.log(z, t, gz, guz, df, inf, dfr, infr, uz, brc, brd, gzDef, crc, best);

    // @ts-expect-error no zlib.promises
    zlib.promises;
}

function useChildProcess(): void {
    const child = spawn("git", ["status"], { cwd: "/tmp", stdio: "pipe" });
    child.stdout.on("data", (chunk: Buffer) => console.log(chunk.length));
    child.on("close", (code: number | null) => console.log(code));
    child.stdin.end();
    const killed: boolean = child.kill("SIGTERM");
    const sameChild: ChildProcess = child.unref().ref();
    void sameChild;
    exec("ls | wc -l", { encoding: "utf8" }, (error, stdout: string) => console.log(error?.code, stdout.trim()));
    exec("ls", (_error, stdout: Buffer) => console.log(stdout.byteLength));
    const head: string = execSync("git rev-parse HEAD", { encoding: "utf8" });
    const raw: Buffer = cp.execSync("true");
    const result = spawnSync("ls", ["-l"], { encoding: "utf8" });
    const out: string = result.stdout;
    const isChild: boolean = child instanceof ChildProcess;
    console.log(killed, head, raw, out, result.status, isChild);

    // @ts-expect-error no fork in Xmas.JS
    cp.fork;
    // @ts-expect-error no IPC: ChildProcess has no send
    child.send("x");
}

async function useReadline(): Promise<void> {
    const rl: Interface = createInterface({ input: Readable.from(["a\nb\n"]), crlfDelay: Infinity });
    rl.on("line", (line: string) => console.log(line));
    rl.close();
    readlineDefault.createInterface({ input: new PassThrough() }).close();
    const ask = rlp.createInterface({ input: new PassThrough(), output: { write: (s: string) => s.length } });
    const answer: string = await ask.question("name? ");
    for await (const line of rlpDefault.createInterface({ input: new PassThrough() })) console.log(line);
    ask.close();
    console.log(answer);

    // @ts-expect-error the event interface has no question()
    rl.question("x");
    // @ts-expect-error readline has no emitKeypressEvents
    readlineDefault.emitKeypressEvents;
}

export { useFs, useStream, useZlib, useChildProcess, useReadline };
