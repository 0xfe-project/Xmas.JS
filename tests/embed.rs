//! What a module reads beside itself, through `xmas bundle` and `xmas compile`:
//!
//! - a `new URL('./worker.ts', import.meta.url)` worker is bundled as its own entry and starts, with
//!   chunks and in one file;
//! - files and directories named by `new URL` and `join(__dirname, ..)` are copied into `_assets/`
//!   and the code finds them there, from any working directory, after the output has moved;
//! - a package's `join(__dirname, '..', 'data', ..)` reads its own file;
//! - `--asset` carries what no literal names;
//! - compiled, all of it is read from the embedded file system: readFile, readdir, stat,
//!   createReadStream, open/read, a worker, a computed `import()`; a write fails with EROFS; a program
//!   that only reads writes nothing to the cache directory;
//! - an embedded executable is written out once when it is spawned, executable, and many processes
//!   spawning it at once all succeed.
#![cfg(feature = "compile")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

fn xmas() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xmas"))
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).replace('\r', ""),
        String::from_utf8_lossy(&output.stderr).replace('\r', ""),
    )
}

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xmas-embed-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    xmas_runtime::paths::canonicalize(&dir).unwrap()
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// This test build's xmas, without its debug info on linux (most of a debug binary).
fn stub() -> &'static Path {
    static STUB: OnceLock<PathBuf> = OnceLock::new();
    STUB.get_or_init(|| {
        let own = PathBuf::from(env!("CARGO_BIN_EXE_xmas"));
        if cfg!(target_os = "linux") {
            let dir = std::env::temp_dir().join(format!("xmas-embed-stub-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let stripped = dir.join("xmas");
            if Command::new("strip")
                .arg("-g")
                .arg("-o")
                .arg(&stripped)
                .arg(&own)
                .status()
                .is_ok_and(|s| s.success())
            {
                return stripped;
            }
        }
        own
    })
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

fn bundle(root: &Path, args: &[&str]) -> String {
    let output = xmas()
        .arg("bundle")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    let (stdout, stderr) = text(&output);
    assert!(
        output.status.success(),
        "xmas bundle {args:?} failed:\n{stdout}\n{stderr}"
    );
    format!("{stdout}{stderr}")
}

/// A cache directory of the test's own, for the compiled program.
fn run_with_cache(exe: &Path, cwd: &Path, cache: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .current_dir(cwd)
        .args(args)
        .env("XMAS_CACHE_DIR", cache)
        .output()
        .unwrap()
}

fn ok(output: Output, what: &str) -> String {
    let (stdout, stderr) = text(&output);
    assert!(
        output.status.success(),
        "{what} failed ({:?}):\n{stdout}\n{stderr}",
        output.status
    );
    stdout
}

fn compile(root: &Path, args: &[&str]) -> String {
    let output = xmas()
        .arg("compile")
        .args(args)
        .args(["--stub", stub().to_str().unwrap()])
        .current_dir(root)
        .output()
        .unwrap();
    ok(output, "xmas compile")
}

/// Every file under `dir`, relative to it.
fn tree(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// A project with a worker, a file and a directory beside the entry, and a package that reads its
/// own data through `__dirname`.
fn project(root: &Path) {
    write(root, "package.json", r#"{"name":"app","type":"module"}"#);
    write(root, "bun.lock", "");
    write(
        root,
        "src/main.ts",
        r#"import { readFileSync, readdirSync } from "node:fs";
import { Worker } from "node:worker_threads";
import { fileURLToPath } from "node:url";
import { greet } from "pkg";
const text = readFileSync(new URL("./data.txt", import.meta.url), "utf8");
const migrations = readdirSync(fileURLToPath(new URL("../migrations/", import.meta.url))).sort();
console.log("data=" + text.trim());
console.log("migrations=" + migrations.join(","));
console.log("pkg=" + greet());
const url = new URL("./worker.ts", import.meta.url);
const worker = new Worker(url, { workerData: 21 });
const answer = await new Promise((resolve) => worker.on("message", resolve));
console.log("worker=" + answer);
await worker.terminate();
if (process.argv[2]) await import("./extra.ts").then((m) => m.default(process.argv[2]));
"#,
    );
    write(
        root,
        "src/worker.ts",
        r#"import { parentPort, workerData } from "node:worker_threads";
import { greet } from "pkg";
parentPort!.postMessage(String((workerData as number) * 2) + " " + greet());
"#,
    );
    write(
        root,
        "src/extra.ts",
        "export default (what: string) => console.log('extra=' + what);\n",
    );
    write(root, "src/data.txt", "hello\n");
    write(root, "migrations/0001-a.sql", "create table a (x);\n");
    write(root, "migrations/0002-b.sql", "create table b (y);\n");
    write(
        root,
        "node_modules/pkg/package.json",
        r#"{"name":"pkg","main":"lib/index.js"}"#,
    );
    write(
        root,
        "node_modules/pkg/lib/index.js",
        "const path = require('path');\nconst fs = require('fs');\nexports.greet = () => fs.readFileSync(path.join(__dirname, '..', 'data', 'hi.txt'), 'utf8').trim();\n",
    );
    write(root, "node_modules/pkg/data/hi.txt", "hi from pkg\n");
}

fn check_project_output(stdout: &str) {
    assert!(stdout.contains("data=hello\n"), "{stdout}");
    assert!(
        stdout.contains("migrations=0001-a.sql,0002-b.sql\n"),
        "{stdout}"
    );
    assert!(stdout.contains("pkg=hi from pkg\n"), "{stdout}");
    assert!(stdout.contains("worker=42 hi from pkg\n"), "{stdout}");
}

#[test]
fn a_worker_is_its_own_chunk_and_assets_are_copied_where_the_code_looks() {
    for split in ["--no-split", "--split"] {
        let root = scratch("bundle");
        project(&root);
        let printed = bundle(&root, &["src/main.ts", split, "-o", "dist"]);
        let files = tree(&root.join("dist"));
        // The worker, built from its TypeScript, never copied as it is.
        let worker: Vec<&String> = files
            .iter()
            .filter(|f| f.starts_with("worker-") && f.ends_with(".js"))
            .collect();
        assert_eq!(worker.len(), 1, "{split}: {files:?}\n{printed}");
        assert!(!files.iter().any(|f| f.ends_with(".ts")), "{files:?}");
        let worker_code = std::fs::read_to_string(root.join("dist").join(worker[0])).unwrap();
        assert!(
            worker_code.contains("postMessage") && !worker_code.contains("as number"),
            "{worker_code}"
        );
        // The file, the directory and the package's data, each at its place in the source tree.
        for asset in [
            "_assets/src/data.txt",
            "_assets/migrations/0001-a.sql",
            "_assets/migrations/0002-b.sql",
            "_assets/node_modules/pkg/data/hi.txt",
        ] {
            assert!(
                files.iter().any(|file| file == asset),
                "{split}: no {asset} in {files:?}"
            );
        }
        // Moved somewhere else and run from a third directory: every reference is relative to the
        // bundle.
        let moved = scratch("moved");
        std::fs::rename(root.join("dist"), moved.join("out")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let elsewhere = scratch("cwd");
        let stdout = ok(
            xmas()
                .arg(moved.join("out").join("main.js"))
                .current_dir(&elsewhere)
                .output()
                .unwrap(),
            "the bundle",
        );
        check_project_output(&stdout);
        std::fs::remove_dir_all(moved).ok();
    }
}

#[test]
fn the_entry_keeps_its_own_url_and_reports_what_it_cannot_follow() {
    let root = scratch("entry");
    write(&root, "bun.lock", "");
    write(
        &root,
        "main.ts",
        "import { fileURLToPath, pathToFileURL } from 'node:url';\n\
         import { dirname, join } from 'node:path';\n\
         const self = fileURLToPath(import.meta.url);\n\
         console.log('main=' + (import.meta.url === pathToFileURL(process.argv[1]).href));\n\
         console.log('self=' + (self === process.argv[1]));\n\
         const here = dirname(fileURLToPath(import.meta.url));\n\
         console.log('dir=' + here.endsWith('_assets'));\n\
         const where = String(import.meta.dirname);\n\
         console.log(join(here, 'x.txt').length > 0, where.length > 0);\n",
    );
    write(&root, "x.txt", "x");
    let printed = bundle(&root, &["main.ts", "-o", "dist"]);
    assert!(printed.contains("warning: main.ts:8:22: import.meta.dirname is used in a way `xmas bundle` cannot follow"), "{printed}");
    assert!(root.join("dist/_assets/x.txt").is_file(), "{printed}");
    let stdout = ok(
        xmas()
            .arg(root.join("dist").join("main.js"))
            .current_dir(&root)
            .output()
            .unwrap(),
        "the bundle",
    );
    assert!(
        stdout.contains("main=true\n")
            && stdout.contains("self=true\n")
            && stdout.contains("dir=true\n"),
        "{stdout}"
    );
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn asset_globs_carry_what_no_literal_names() {
    let root = scratch("asset");
    write(&root, "bun.lock", "");
    write(
        &root,
        "src/main.ts",
        "import { readdirSync, readFileSync } from 'node:fs';\nimport { join } from 'node:path';\n\
         const dir = join(import.meta.dirname, '..', ['tem', 'plates'].join(''));\n\
         const names = readdirSync(dir).sort();\n\
         console.log(names.join(',') + ':' + names.map((n) => readFileSync(join(dir, n), 'utf8').trim()).join(','));\n",
    );
    write(&root, "templates/a.html", "A");
    write(&root, "templates/b.html", "B");
    write(&root, "templates/notes.md", "not carried");
    let printed = bundle(
        &root,
        &["src/main.ts", "-o", "dist", "--asset", "templates/*.html"],
    );
    assert!(printed.contains("_assets/  2 files"), "{printed}");
    let stdout = ok(
        xmas()
            .arg(root.join("dist/main.js"))
            .current_dir(&root)
            .output()
            .unwrap(),
        "the bundle",
    );
    assert_eq!(stdout, "a.html,b.html:A,B\n");
    // A glob that matches nothing is an error, not a silent no-op.
    let output = xmas()
        .args(["bundle", "src/main.ts", "--asset", "nothing/**/*.x"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        !output.status.success() && text(&output).1.contains("matches no file"),
        "{:?}",
        text(&output)
    );
    std::fs::remove_dir_all(root).ok();
}

const PROBE: &str = r#"
import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { join } from "node:path";
export default async function probe() {
  const file = join(import.meta.dirname, "data.txt");
  const assets = join(import.meta.dirname, "..");
  console.log("root=" + process.argv[1]);
  console.log("readdir=" + fs.readdirSync(assets, { withFileTypes: true }).map((d) => d.name + (d.isDirectory() ? "/" : "")).sort().join(","));
  console.log("readdirp=" + (await fsp.readdir(join(assets, "migrations"))).sort().join(","));
  const stat = fs.statSync(file);
  console.log("stat=" + stat.size + "," + stat.isFile() + "," + fs.statSync(assets).isDirectory() + "," + fs.lstatSync(file).isFile());
  console.log("exists=" + fs.existsSync(file) + "," + fs.existsSync(join(assets, "nope")) + "," + (await fsp.stat(file)).size);
  console.log("read=" + fs.readFileSync(file, "utf8").trim() + "," + (await fsp.readFile(file, "utf8")).trim() + "," + fs.readFileSync(file).length);
  await fsp.access(file);
  console.log("realpath=" + (fs.realpathSync(file) === file) + "," + ((await fsp.realpath(file)) === file));
  const fd = fs.openSync(file, "r");
  const buffer = Buffer.alloc(3);
  fs.readSync(fd, buffer, 0, 3, 1);
  console.log("pread=" + buffer.toString() + "," + fs.fstatSync(fd).size);
  fs.closeSync(fd);
  const handle = await fsp.open(file);
  console.log("handle=" + (await handle.readFile("utf8")).trim());
  await handle.close();
  const pieces = [];
  for await (const piece of fs.createReadStream(file, { encoding: "utf8" })) pieces.push(piece);
  console.log("stream=" + pieces.join("").trim());
  const refused = [];
  for (const write of [
    () => fs.writeFileSync(file, "x"),
    () => fs.appendFileSync(file, "x"),
    () => fs.mkdirSync(join(assets, "new")),
    () => fs.unlinkSync(file),
    () => fs.rmSync(assets, { recursive: true }),
    () => fs.renameSync(file, file + ".2"),
    () => fs.openSync(file, "w"),
  ]) {
    try { write(); refused.push("WROTE"); } catch (error) { refused.push(error.code); }
  }
  try { await fsp.writeFile(file, "x"); refused.push("WROTE"); } catch (error) { refused.push(error.code); }
  try { await fsp.mkdir(join(assets, "x")); refused.push("WROTE"); } catch (error) { refused.push(error.code); }
  console.log("writes=" + refused.join(","));
  // Copied out of it is a copy like any other.
  fs.copyFileSync(file, join(process.cwd(), "copied.txt"));
  console.log("copied=" + fs.readFileSync(join(process.cwd(), "copied.txt"), "utf8").trim());
  // A computed import() of a file carried with --asset.
  const name = ["plug", "in.js"].join("");
  const plugin = await import(join(import.meta.dirname, "..", "plugins", name));
  console.log("plugin=" + plugin.default());
}
"#;

#[test]
fn compiled_the_program_reads_its_files_where_they_are_and_cannot_write_them() {
    let root = scratch("compile");
    project(&root);
    write(&root, "src/extra.ts", &format!("{PROBE}\n"));
    write(
        &root,
        "plugins/plugin.js",
        "export default () => 'loaded from the embedded file system';\n",
    );
    let printed = compile(
        &root,
        &["src/main.ts", "-o", "app", "--asset", "plugins/*.js"],
    );
    assert!(printed.contains("read in place"), "{printed}");
    let exe = root.join(exe_name("app"));

    let cache = root.join("cache");
    let user = root.join("user");
    std::fs::create_dir_all(&user).unwrap();
    // Every source is gone: what the program reads can only come from the executable.
    for gone in ["src", "migrations", "node_modules", "plugins"] {
        std::fs::remove_dir_all(root.join(gone)).unwrap();
    }
    let stdout = ok(
        run_with_cache(&exe, &user, &cache, &["probe"]),
        "the executable",
    );
    check_project_output(&stdout);
    let embedded = PathBuf::from(format!("{}.xmasfs", exe.display()));
    let line = |key: &str| {
        stdout
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .unwrap_or_else(|| panic!("no {key}= in:\n{stdout}"))
            .to_owned()
    };
    assert_eq!(Path::new(&line("root")), embedded.join("main.js"));
    assert!(
        line("readdir").contains("migrations/")
            && line("readdir").contains("node_modules/")
            && line("readdir").contains("src/"),
        "{stdout}"
    );
    assert_eq!(line("readdirp"), "0001-a.sql,0002-b.sql");
    assert_eq!(line("stat"), "6,true,true,true");
    assert_eq!(line("exists"), "true,false,6");
    assert_eq!(line("read"), "hello,hello,6");
    assert_eq!(line("realpath"), "true,true");
    assert_eq!(line("pread"), "ell,6");
    assert_eq!(line("handle"), "hello");
    assert_eq!(line("stream"), "hello");
    assert_eq!(
        line("writes"),
        "EROFS,EROFS,EROFS,EROFS,EROFS,EROFS,EROFS,EROFS,EROFS"
    );
    assert_eq!(line("copied"), "hello");
    assert_eq!(line("plugin"), "loaded from the embedded file system");
    // A program that only reads writes nothing to the cache, and nothing beside the executable.
    assert!(!cache.exists(), "the cache has {:?}", tree(&cache));
    assert!(!embedded.exists());
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn an_embedded_executable_is_written_out_once_and_spawned() {
    let root = scratch("spawn");
    write(&root, "bun.lock", "");
    // A program to spawn, carried because a literal names it.
    let tool = if cfg!(windows) {
        "bin/tool.exe"
    } else {
        "bin/tool.sh"
    };
    if cfg!(windows) {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::copy(
            Path::new(&system).join("System32").join("hostname.exe"),
            root.join(tool),
        )
        .unwrap();
    } else {
        write(&root, tool, "#!/bin/sh\necho \"tool-ok $1\"\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root.join(tool), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
    }
    write(
        &root,
        "main.ts",
        &format!(
            "import {{ execFileSync }} from 'node:child_process';\n\
             import {{ fileURLToPath }} from 'node:url';\n\
             const tool = fileURLToPath(new URL('./{tool}', import.meta.url));\n\
             // hostname.exe with an argument would try to set the name.\n\
             const args = process.platform === 'win32' ? [] : ['x'];\n\
             const out = execFileSync(tool, args, {{ encoding: 'utf8' }}).trim();\n\
             console.log('ran=' + (out.length > 0) + ' ' + (process.platform === 'win32' ? 'tool-ok' : out));\n"
        ),
    );
    compile(&root, &["main.ts", "-o", "app"]);
    std::fs::remove_dir_all(root.join("bin")).unwrap();
    let exe = root.join(exe_name("app"));
    let cache = root.join("cache");

    // Eight first runs at once, each spawning the tool.
    let children: Vec<_> = (0..8)
        .map(|_| {
            Command::new(&exe)
                .current_dir(&root)
                .env("XMAS_CACHE_DIR", &cache)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let stdout = ok(child.wait_with_output().unwrap(), "a run");
        assert!(stdout.starts_with("ran=true tool-ok"), "{stdout}");
    }
    // Only the tool is written out, once, under this xmas and this payload, executable; no
    // temporary file is left.
    let written = tree(&cache);
    assert_eq!(written.len(), 1, "{written:?}");
    let name = tool.rsplit('/').next().unwrap();
    assert!(
        written[0].starts_with(&format!("embed/{}-", env!("CARGO_PKG_VERSION"))),
        "{written:?}"
    );
    assert!(
        written[0].ends_with(&format!("/{tool}")) || written[0].ends_with(name),
        "{written:?}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(cache.join(&written[0]))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    }
    // The next run uses it as it is.
    let stdout = ok(run_with_cache(&exe, &root, &cache, &[]), "a later run");
    assert!(stdout.starts_with("ran=true"), "{stdout}");
    assert_eq!(tree(&cache), written);
    std::fs::remove_dir_all(root).ok();
}
