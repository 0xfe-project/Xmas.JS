// Usage checks for xmas:shell (and its globals), xmas:sqlite, xmas:image, xmas:realm,
// xmas:semver and xmas:test. Type-checked only, never run.

import { $ as shell$, ProcessOutput as Output, glob as shellGlob, fs as shellFs, chalk as shellChalk } from "xmas:shell";
import { Database, SQLiteError, constants as sqliteConstants } from "xmas:sqlite";
import DefaultDatabase from "xmas:sqlite";
import nodeSqlite, { DatabaseSync, StatementSync, constants as nodeSqliteConstants } from "node:sqlite";
import { Image } from "xmas:image";
import createRealmDefault, { createRealm, Realm } from "xmas:realm";
import { spawn as spawnPty, type Pty, type PtyExit } from "xmas:pty";
import semver, { order } from "xmas:semver";
import { describe, test, it, expect, beforeEach, mock, spyOn, jest, vi, setDefaultTimeout, type Mock } from "xmas:test";
import nodeUtil, { TextDecoder as NodeUtilTextDecoder, TextEncoder as NodeUtilTextEncoder } from "node:util";
import nodeOs, { version as nodeOsVersion } from "node:os";
import http2, {
    connect as h2Connect,
    constants as h2Constants,
    getDefaultSettings as h2DefaultSettings,
    sensitiveHeaders as h2SensitiveHeaders,
    type ClientHttp2Session,
    type ClientHttp2Stream,
} from "node:http2";
import { PassThrough } from "node:stream";

async function shellModule(): Promise<void> {
    const head: Output = await shell$`git rev-parse --short HEAD`;
    const text: string = head.stdout.trim();
    const code: number | null = head.exitCode;
    const ok: boolean = head.ok;

    const relaxed = shell$({ nothrow: true, quiet: true, cwd: "/tmp" });
    const failed = await relaxed`exit 1`;
    const sig: number | null = failed.signal;
    const lines: string[] = head.lines();
    const parsed: unknown = head.json();
    const decoded: string = head.text("utf8");
    const ctrl = new AbortController();
    const withSignal: Output = await shell$({ signal: ctrl.signal })`echo hi`;

    const piped = await shell$`printf one`.pipe`wc -w`;
    const piped2 = await shell$`printf a`.pipe(shell$`tr a-z A-Z`).timeout("1s").nothrow();
    const synced: Output = shell$.sync`echo ${text} ${shell$.raw("| cat")}`;
    shell$.verbose = false;
    shell$.prefix = "set -e; ";

    const files: string[] = await shellGlob(["src/**/*.ts", "*.{json,md}"], { absolute: true });
    const filesSync: string[] = shellGlob.sync("*.ts");

    const json: unknown = await shellFs.readJson("package.json");
    shellFs.writeJsonSync("out.json", { a: 1 }, { spaces: 4 });
    await shellFs.ensureDir("build");

    const red: string = shellChalk.red.bold("x") + shellChalk.hex("#f00")("y") + shellChalk.bgRgb(1, 2, 3)("z");

    try {
        await shell$`false`;
    } catch (error) {
        if (error instanceof shell$.ProcessError) {
            const c: string = error.command;
            const e: number | null = error.exitCode;
        }
    }
    void [code, ok, sig, lines, parsed, decoded, withSignal, piped, piped2, synced, files, filesSync, json, red];
}

function ptyUse(): void {
    const pty: Pty = spawnPty("/bin/sh", [], { cols: 80, rows: 24, cwd: "/tmp" });
    const unsub = pty.onData((chunk: Uint8Array) => void chunk);
    pty.write("echo hi\n");
    pty.resize(100, 40);
    pty.kill("SIGTERM");
    pty.close();
    const done: Promise<PtyExit> = pty.exited;
    unsub();
    void done;
}

// The same API as globals, no import.
async function shellGlobals(): Promise<void> {
    cd("/tmp");
    const out: ProcessOutput = await $`ls -la`;
    const p: ProcessPromise = $`sleep 1`.quiet();
    await within(async () => {
        $.cwd = "/";
        await $`pwd`;
    });
    await sleep("500ms");
    await sleep(10);
    echo`done ${out}`;
    echo("a", 1, out);
    const answer: string | null = await question("Name? ", { choices: ["a", "b"] });
    const input: string = await stdin();
    const value: number = await retry(3, 100, async () => 42);
    const value2: string = await retry(2, () => "x");
    const next: () => number = expBackoff();
    const spun: number = await spinner("working", () => 1);
    const git: string = await which("git");
    const maybe: string | null = await which("nope", { nothrow: true });
    const dir: string = tmpdir("a", "b");
    const file: string = tmpfile("x.txt", "hello");
    const args = minimist(["--port", "80", "-v", "x"], { boolean: ["v"], alias: { p: "port" } });
    const rest: unknown[] = args._;
    const port: unknown = argv.port;
    const env: Record<string, string> = dotenv.config(".env");
    const procs = await ps.lookup({ command: "node" });
    const firstPid: number | undefined = procs[0]?.pid;
    await kill(1234, "SIGTERM");
    const text: string = fs.readFileSync("a.txt", "utf8");
    const textAsync: string = await fs.readFile("a.txt", "utf8");
    const home: string = os.homedir();
    const osVersion: string = os.version();
    const joined: string = path.join("a", "b");
    const quoted: string = quote("it's") + quotePowerShell("x");
    useBash();
    usePowerShell();
    usePwsh();
    syncProcessCwd();
    const version: string = versions.xmas;
    const coloured: string = chalk.green("ok");
    const viaClass = new ProcessOutput("out", "", 0, null);
    const isErr: boolean = new Error() instanceof ProcessError;
    void [p, answer, input, value, value2, next, spun, git, maybe, dir, file, rest, port, env, firstPid];
    void [text, textAsync, home, osVersion, joined, quoted, version, coloured, viaClass, isErr];
}

function sqlite(): void {
    using db = new Database(":memory:", { safeIntegers: true });
    db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, data BLOB)");
    const changed = db.run("INSERT INTO t (name, data) VALUES (?, ?)", "a", new Uint8Array([1, 2]));
    const id: number | bigint = changed.lastInsertRowid;
    const query = db.query<{ id: number; name: string }, [string]>("SELECT id, name FROM t WHERE name = ?");
    const row = query.get("a");
    const name: string | undefined = row?.name;
    const rows: { id: number; name: string }[] = query.all("a");
    const named = db.prepare("SELECT * FROM t WHERE name = $name").all({ $name: "a" });
    const insert = db.transaction((names: string[]) => {
        for (const n of names) db.run("INSERT INTO t (name) VALUES (?)", n);
        return names.length;
    });
    const count: number = insert.immediate(["b", "c"]);
    const ro = new DefaultDatabase("file.db", sqliteConstants.SQLITE_OPEN_READONLY);
    try {
        ro.run("DELETE FROM t");
    } catch (error) {
        if (error instanceof SQLiteError) {
            const code: string | undefined = error.code;
        }
    }
    // @ts-expect-error Statement has no `bind` in Xmas.JS.
    query.bind("a");
    void [id, name, rows, named, count];
}

function nodeSqliteUse(): void {
    using db = new DatabaseSync(":memory:", {
        open: false,
        readOnly: false,
        readBigInts: true,
        enableForeignKeyConstraints: true,
        allowBareNamedParameters: true,
        allowUnknownNamedParameters: false,
        timeout: 1000,
    });
    const opened: boolean = db.isOpen;
    db.open();
    const loc: string | null = db.location();
    db.exec("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT)");
    const stmt: StatementSync = db.prepare("INSERT INTO items (name) VALUES (:name)");
    const sql: string = stmt.sourceSQL;
    stmt.setReadBigInts(true);
    stmt.setAllowBareNamedParameters(true);
    stmt.setAllowUnknownNamedParameters(false);
    stmt.setReturnArrays(false);
    const changed = stmt.run({ name: "a" });
    const changes: number | bigint = changed.changes;
    const rowid: number | bigint = changed.lastInsertRowid;
    const query = db.prepare("SELECT id, name FROM items WHERE id = ?");
    const one = query.get(1);
    const all = query.all(1);
    for (const row of query.iterate(1)) {
        void row;
    }
    const ro = new nodeSqlite.DatabaseSync(new URL("file:///tmp/test.db?mode=ro"), { readOnly: true });
    ro.close();
    const okConst: 0 = nodeSqliteConstants.SQLITE_OK;
    void [opened, loc, sql, changes, rowid, one, all, okConst];
}

async function image(bytes: Uint8Array): Promise<void> {
    const img = new Image(bytes);
    const { width, height } = await img.metadata();
    const jpeg: Uint8Array = await img.resize(width / 2, height / 2).jpeg({ quality: 70 }).buffer();
    const png: Uint8Array = await img.png().buffer();
    // @ts-expect-error png() takes no options.
    img.png({ quality: 1 });
    void [jpeg, png];
}

async function realm(): Promise<void> {
    const r: Realm = createRealm({ name: "sandbox" });
    const evaluation = await r.evaluate("export default 1 + 1;", {
        identifier: "main.ts",
        linker: async (specifier) => (specifier === "host" ? r.values({ answer: 42 }) : undefined),
        timeoutMs: 100,
    });
    const turnEvaluation = await r.evaluate("export default 1 + 2;", {
        turnTimeoutMs: 100,
    });
    const combinedEvaluation = await r.evaluate("export default 1 + 3;", {
        timeoutMs: 500,
        turnTimeoutMs: 100,
    });
    const value: unknown = evaluation.value;
    void [turnEvaluation, combinedEvaluation];
    const fn = await r.eval("(a, b) => a + b");
    const parses: boolean = r.parses("export const x = 1;");
    r.provide("config", { default: { debug: true } });
    r.kill();
    const killed: boolean = r.killed;
    const other: Realm = createRealmDefault();
    void [value, fn, parses, killed, other];
}

function semverUse(): void {
    const a: -1 | 0 | 1 = order("1.2.3", "1.10.0");
    const b: number = semver.order("2.0.0", "2.0.0-rc.1");
    // @ts-expect-error there is no satisfies.
    semver.satisfies("1.0.0", "^1");
    void [a, b];
}

function testing(): void {
    setDefaultTimeout(10_000);
    describe("math", () => {
        let calls: Mock<(n: number) => number>;
        beforeEach(() => {
            calls = mock((n: number) => n * 2);
        });
        test("adds", () => {
            expect(1 + 1).toBe(2);
            expect({ a: 1, b: undefined }).toEqual({ a: 1 });
            expect([1, 2, 3]).toContain(2);
            expect("hello").toMatch(/ell/);
            expect({ a: { b: 1 } }).toHaveProperty("a.b", 1);
            expect(() => { throw new TypeError("boom"); }).toThrow(TypeError);
            expect(5).not.toBeNegative();
            expect({ id: 1 }).toEqual({ id: expect.any(Number) });
        });
        it("mocks", async () => {
            expect(calls(2)).toBe(4);
            expect(calls).toHaveBeenCalledWith(2);
            const spy = spyOn(Math, "max");
            Math.max(1, 2);
            expect(spy).toHaveBeenCalledTimes(1);
            spy.mockRestore();
            const f = jest.fn(() => "x").mockReturnValueOnce("y");
            const g = vi.fn();
            g(1, 2);
            expect(g.mock.calls[0]).toEqual([1, 2]);
            await expect(Promise.resolve(3)).resolves.toBe(3);
            await expect(Promise.reject(new Error("no"))).rejects.toThrow("no");
            void f;
        });
        test.each([[1, 2, 3], [2, 3, 5]])("%d + %d = %d", (a, b, sum) => {
            expect(a + b).toBe(sum);
        });
        test.skipIf(true)("skipped", () => {});
        test.todo("later");
        test("with done", (done) => { done(); }, 1000);
    });
    // @ts-expect-error no snapshot testing.
    expect(1).toMatchSnapshot();
    // @ts-expect-error jest has no fake timers here.
    jest.useFakeTimers();
}

// @ts-expect-error `read` on globalThis is a leaked temporal.js helper, not API.
read;
// @ts-expect-error xmas:shell has no `fetch` export.
import { fetch as shellFetch } from "xmas:shell";
// @ts-expect-error xmas:entry is internal and not importable.
import * as entry from "xmas:entry";
// @ts-expect-error node:sqlite is prefix-only; bare "sqlite" is not declared.
import * as bareSqlite from "sqlite";
// @ts-expect-error bun:sqlite is not aliased or declared.
import * as bunSqlite from "bun:sqlite";

async function http2Use(): Promise<void> {
    const session: ClientHttp2Session = h2Connect("https://127.0.0.1:8443", {
        rejectUnauthorized: false,
        settings: h2DefaultSettings(),
    });
    const alpn: string | undefined = session.alpnProtocol;
    const req: ClientHttp2Stream = session.request(
        {
            [h2Constants.HTTP2_HEADER_METHOD]: "POST",
            [h2Constants.HTTP2_HEADER_PATH]: "/bidi",
        },
        { endStream: false },
    );
    req.on("response", (headers, flags) => {
        const status: number | undefined = headers[":status"];
        const sensitive: string[] | undefined = headers[h2SensitiveHeaders];
        void [status, flags, sensitive];
    });
    req.on("trailers", (trailers, flags) => {
        const grpcStatus = trailers["grpc-status"];
        void [grpcStatus, flags];
    });
    req.on("aborted", () => {});
    req.on("error", () => {});
    req.pause();
    req.resume();
    req.pipe(new PassThrough());
    req.write("chunk");
    req.end();
    for await (const chunk of req) {
        void chunk;
    }
    const rst: number = req.rstCode;
    const sent = req.sentHeaders;
    session.ping(new Uint8Array(8), (err, duration, payload) => {
        void [err, duration, payload];
    });
    session.ref().unref();
    session.close(() => session.destroy());
    const alt = http2.connect("http://127.0.0.1:8080");
    alt.destroy();
    void [alpn, rst, sent];
}

void [shellModule, shellGlobals, ptyUse, sqlite, nodeSqliteUse, image, realm, semverUse, testing, http2Use, shellFetch, entry, bareSqlite, bunSqlite];
const compatUtilDec: typeof globalThis.TextDecoder = NodeUtilTextDecoder;
const compatUtilEnc: typeof globalThis.TextEncoder = NodeUtilTextEncoder;
const compatDefaultDec: typeof globalThis.TextDecoder = nodeUtil.TextDecoder;
const compatDefaultEnc: typeof globalThis.TextEncoder = nodeUtil.TextEncoder;
const compatOsVer: string = nodeOsVersion() + nodeOs.version();
void [compatUtilDec, compatUtilEnc, compatDefaultDec, compatDefaultEnc, compatOsVer];
export {};
