//! `xmas compile` end to end: the executable it writes, run as a user runs it.
//!
//! - a program runs from its embedded file system (`<exe>.xmasfs/`), and leaves nothing on disk;
//! - the working directory is the user's, and `process.argv` is `[exe, entry, ...args]`;
//! - an executable of the format before (XMASPK2, a tar.gz) still runs: more than one file is
//!   unpacked once, atomically: a run killed before the rename, an unfinished directory, many first
//!   runs at once, two programs side by side;
//! - `--from` a bundle directory, `--packages deps` carrying a minimal node_modules;
//!
//! What a compiled program reads from its embedded file system is tests/embed.rs.
//! - `--stub` and `--target` (from a fake release: a local directory with SHA256SUMS).
//!
//! The stub is this test build's own xmas (on linux with its debug info stripped, which is most of a
//! debug binary). Only builds with the bundler have the command.
#![cfg(feature = "compile")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const VERSION: &str = env!("CARGO_PKG_VERSION");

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
        "xmas-compile-{name}-{}-{}",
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

/// The stub every test packs onto.
fn stub() -> &'static Path {
    static STUB: OnceLock<PathBuf> = OnceLock::new();
    STUB.get_or_init(|| {
        let own = PathBuf::from(env!("CARGO_BIN_EXE_xmas"));
        if cfg!(target_os = "linux") {
            let dir = std::env::temp_dir().join(format!("xmas-compile-stub-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let stripped = dir.join("xmas");
            let ok = Command::new("strip")
                .arg("-g")
                .arg("-o")
                .arg(&stripped)
                .arg(&own)
                .status()
                .is_ok_and(|s| s.success());
            if ok {
                return stripped;
            }
        }
        own
    })
}

/// A home of its own: every directory a program could be unpacked to is inside it.
struct Home {
    root: PathBuf,
}

impl Home {
    fn new(root: &Path) -> Home {
        let home = Home { root: root.join("home") };
        std::fs::create_dir_all(&home.root).unwrap();
        home
    }

    fn apply(&self, command: &mut Command) {
        command
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .env("XDG_CACHE_HOME", self.root.join(".cache"))
            .env("LOCALAPPDATA", self.root.join("AppData").join("Local"))
            .env_remove("XMAS_CACHE_DIR");
    }

    /// Where programs are unpacked, for this platform.
    fn apps(&self) -> PathBuf {
        let cache = if cfg!(windows) {
            self.root.join("AppData").join("Local")
        } else if cfg!(target_os = "macos") {
            self.root.join("Library").join("Caches")
        } else {
            self.root.join(".cache")
        };
        cache.join("xmas").join("apps")
    }

    /// Every file and directory under the home, relative to it.
    fn everything(&self) -> Vec<String> {
        let mut out = Vec::new();
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                if path.is_dir() {
                    walk(root, &path, out);
                }
            }
        }
        walk(&self.root, &self.root, &mut out);
        out.sort();
        out
    }
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

/// `xmas compile <args>` in `cwd`, which must succeed; the output, printed.
fn compile(cwd: &Path, home: &Home, args: &[&str]) -> String {
    let mut command = xmas();
    command.current_dir(cwd).arg("compile").args(args);
    home.apply(&mut command);
    let output = command.output().unwrap();
    let (stdout, stderr) = text(&output);
    assert!(output.status.success(), "xmas compile {args:?} failed:\n{stdout}\n{stderr}");
    stdout + &stderr
}

fn run(exe: &Path, cwd: &Path, home: &Home, args: &[&str]) -> Output {
    let mut command = Command::new(exe);
    command.current_dir(cwd).args(args);
    home.apply(&mut command);
    command.output().unwrap()
}

fn run_ok(exe: &Path, cwd: &Path, home: &Home, args: &[&str]) -> String {
    let output = run(exe, cwd, home, args);
    let (stdout, stderr) = text(&output);
    assert!(output.status.success(), "{} failed ({:?}):\n{stdout}\n{stderr}", exe.display(), output.status);
    stdout
}

fn line<'a>(stdout: &'a str, key: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("no {key}= in:\n{stdout}"))
}

const REPORT: &str = r#"
console.log("cwd=" + process.cwd());
console.log("args=" + JSON.stringify(process.argv.slice(2)));
console.log("argv1=" + process.argv[1]);
console.log("url=" + import.meta.url);
console.log("filename=" + import.meta.filename);
console.log("main=" + import.meta.main);
"#;

#[test]
fn a_program_runs_from_its_embedded_files_in_the_users_directory() {
    let root = scratch("memory");
    let home = Home::new(&root);
    write(&root, "app/main.ts", &format!("const n: number = 41;\nconsole.log('answer=' + (n + 1));\n{REPORT}"));
    let printed = compile(&root, &home, &["app/main.ts", "-o", "bin/hello", "--stub", stub().to_str().unwrap()]);
    assert!(printed.contains("read in place"), "{printed}");
    let exe = root.join("bin").join(exe_name("hello"));
    assert!(exe.is_file());

    let user = root.join("somewhere/else");
    std::fs::create_dir_all(&user).unwrap();
    let stdout = run_ok(&exe, &user, &home, &["one", "--two"]);
    assert_eq!(line(&stdout, "answer"), "42");
    assert_eq!(Path::new(line(&stdout, "cwd")), user);
    assert_eq!(line(&stdout, "args"), r#"["one","--two"]"#);
    // The entry is in the executable's embedded file system: `<exe>.xmasfs/main.js`.
    let entry = root.join("bin").join(format!("{}.xmasfs", exe_name("hello"))).join("main.js");
    assert_eq!(Path::new(line(&stdout, "filename")), entry);
    assert_eq!(Path::new(line(&stdout, "argv1")), entry);
    let url = line(&stdout, "url");
    assert!(url.starts_with("file://") && url.ends_with(&format!("/bin/{}.xmasfs/main.js", exe_name("hello"))), "{url}");
    assert_eq!(line(&stdout, "main"), "true");
    // Nothing unpacked, nothing cached, nothing written beside the executable.
    assert_eq!(home.everything(), Vec::<String>::new());
    let mut beside: Vec<_> = std::fs::read_dir(root.join("bin")).unwrap().flatten().map(|e| e.file_name()).collect();
    beside.sort();
    assert_eq!(beside, [std::ffi::OsString::from(exe_name("hello"))]);
    std::fs::remove_dir_all(root).ok();
}

/// An executable of the format before this one (XMASPK2): `files` packed as a tar.gz onto the stub,
/// as xmas compile v2 wrote it.
fn v2_exe(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    use std::io::Write;
    let files: Vec<xmas_runtime::pack::PackFile> = files
        .iter()
        .map(|(name, data)| xmas_runtime::pack::PackFile { name: (*name).into(), data: data.as_bytes().to_vec(), executable: false })
        .collect();
    let payload = xmas_runtime::pack::make_v2_payload(VERSION, "main.js", &files).unwrap();
    let exe = root.join(exe_name(name));
    std::fs::copy(stub(), &exe).unwrap();
    let mut file = std::fs::OpenOptions::new().append(true).open(&exe).unwrap();
    file.write_all(&payload).unwrap();
    file.write_all(&(payload.len() as u64).to_le_bytes()).unwrap();
    file.write_all(xmas_runtime::pack::V2_MAGIC).unwrap();
    exe
}

/// A v2 program with a file beside it, read through import.meta.url.
fn v2_assets_app(root: &Path, message: &str) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    let main = format!(
        "import {{ readFileSync }} from 'node:fs';\n\
         const text = readFileSync(new URL('./public/msg.txt', import.meta.url), 'utf8');\n\
         console.log('msg=' + text.trim());\n\
         console.log('dirname=' + import.meta.dirname);\n\
         await new Promise((r) => setTimeout(r, 200));\n{REPORT}"
    );
    v2_exe(root, "app", &[("main.js", &main), ("public/msg.txt", message)])
}

/// A program with a file beside it, read through import.meta.url.
#[allow(dead_code)]
fn assets_app(root: &Path, message: &str) {
    write(
        root,
        "main.ts",
        &format!(
            "import {{ readFileSync }} from 'node:fs';\n\
             const text = readFileSync(new URL('./public/msg.txt', import.meta.url), 'utf8');\n\
             console.log('msg=' + text.trim());\n\
             console.log('dirname=' + import.meta.dirname);\n\
             await new Promise((r) => setTimeout(r, 200));\n{REPORT}"
        ),
    );
    write(root, "public/msg.txt", message);
}

fn unpacked_dirs(home: &Home) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(home.apps())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_v2_executable_is_unpacked_atomically_and_a_killed_run_is_recovered() {
    let root = scratch("assets");
    let home = Home::new(&root);
    let exe = v2_assets_app(&root, "hello from public");
    let user = root.join("user");
    std::fs::create_dir_all(&user).unwrap();

    // Killed after unpacking, before the rename: only a temporary directory is left.
    let mut killed = Command::new(&exe);
    killed.current_dir(&user).env("XMAS_PACK_ABORT_BEFORE_RENAME", "1");
    home.apply(&mut killed);
    let killed = killed.output().unwrap();
    assert!(!killed.status.success());
    let left = unpacked_dirs(&home);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with('.') && left[0].contains(".tmp-"), "{left:?}");

    // The next run unpacks again and runs.
    let stdout = run_ok(&exe, &user, &home, &["x"]);
    assert_eq!(line(&stdout, "msg"), "hello from public");
    assert_eq!(Path::new(line(&stdout, "cwd")), user);
    assert_eq!(line(&stdout, "args"), r#"["x"]"#);
    let finished: Vec<String> = unpacked_dirs(&home).into_iter().filter(|n| !n.starts_with('.')).collect();
    assert_eq!(finished.len(), 1);
    assert!(finished[0].starts_with(&format!("{VERSION}-")), "{finished:?}");
    let dir = home.apps().join(&finished[0]);
    assert_eq!(Path::new(line(&stdout, "dirname")), dir);
    assert!(dir.join(".xmas-complete").is_file());

    // A directory whose mark is gone (an older, non-atomic unpacking, cut short) is replaced.
    std::fs::remove_file(dir.join(".xmas-complete")).unwrap();
    std::fs::write(dir.join("public/msg.txt"), "half").unwrap();
    let stdout = run_ok(&exe, &user, &home, &[]);
    assert_eq!(line(&stdout, "msg"), "hello from public");
    assert!(dir.join(".xmas-complete").is_file());
    // And nothing under ~/.xmas.
    assert!(!home.root.join(".xmas").exists());
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn v2_first_runs_at_once_and_two_programs_side_by_side() {
    let root = scratch("side");
    let home = Home::new(&root);
    let one = root.join("one");
    let two = root.join("two");
    v2_assets_app(&one, "version one");
    v2_assets_app(&two, "version two");

    // Four first runs of each, all at once.
    let mut children = Vec::new();
    for _ in 0..4 {
        for (dir, expected) in [(&one, "version one"), (&two, "version two")] {
            let mut command = Command::new(dir.join(exe_name("app")));
            command.current_dir(&root).stdout(Stdio::piped()).stderr(Stdio::piped());
            home.apply(&mut command);
            children.push((command.spawn().unwrap(), expected));
        }
    }
    for (child, expected) in children {
        let output = child.wait_with_output().unwrap();
        let (stdout, stderr) = text(&output);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert_eq!(line(&stdout, "msg"), expected);
        assert_eq!(Path::new(line(&stdout, "cwd")), root);
    }
    // One directory each, named for this xmas, and no temporary directory left over.
    let dirs = unpacked_dirs(&home);
    assert_eq!(dirs.len(), 2, "{dirs:?}");
    assert!(dirs.iter().all(|d| d.starts_with(&format!("{VERSION}-"))), "{dirs:?}");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn from_a_bundle_directory_with_chunks() {
    let root = scratch("from");
    let home = Home::new(&root);
    write(&root, "src/main.ts", "const { hello } = await import('./lib.ts');\nconsole.log('said=' + hello());\n");
    write(&root, "src/lib.ts", "export const hello = (): string => 'from a chunk';\n");
    let bundled = xmas().current_dir(&root).args(["bundle", "src/main.ts", "--split", "-o", "dist"]).output().unwrap();
    assert!(bundled.status.success(), "{:?}", text(&bundled));
    let printed = compile(&root, &home, &["--from", "dist", "-o", "out", "--stub", stub().to_str().unwrap()]);
    assert!(printed.contains("2 files"), "{printed}");
    let stdout = run_ok(&root.join(exe_name("out")), &home.root, &home, &[]);
    assert_eq!(line(&stdout, "said"), "from a chunk");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn packages_left_as_imports_are_carried_and_nothing_else() {
    let root = scratch("deps");
    let home = Home::new(&root);
    write(
        &root,
        "package.json",
        r#"{"name":"app","type":"module","dependencies":{"dep-a":"1.0.0"},"devDependencies":{"dev-b":"1.0.0"}}"#,
    );
    write(&root, "node_modules/dep-a/package.json", r#"{"name":"dep-a","version":"1.0.0","type":"module","main":"index.js","dependencies":{"dep-x":"1.0.0"},"devDependencies":{"junk":"1.0.0"}}"#);
    write(&root, "node_modules/dep-a/index.js", "import { x } from 'dep-x';\nexport const a = 'a+' + x;\n");
    write(&root, "node_modules/dep-x/package.json", r#"{"name":"dep-x","version":"1.0.0","type":"module","main":"index.js"}"#);
    write(&root, "node_modules/dep-x/index.js", "export const x = 'x';\n");
    write(&root, "node_modules/dev-b/package.json", r#"{"name":"dev-b","version":"1.0.0","type":"module","main":"index.js"}"#);
    write(&root, "node_modules/dev-b/index.js", "export const b = 'b';\n");
    write(&root, "node_modules/junk/package.json", r#"{"name":"junk","version":"1.0.0"}"#);
    write(&root, "node_modules/junk/index.js", "module.exports = 1;\n");
    write(&root, "src/main.ts", "import { a } from 'dep-a';\nimport { b } from 'dev-b';\nconsole.log('got=' + a + ',' + b);\n");

    let printed = compile(&root, &home, &["src/main.ts", "--packages", "deps", "-o", "app", "--stub", stub().to_str().unwrap()]);
    assert!(printed.contains("Carrying 2 packages in node_modules") && printed.contains("dep-a, dep-x"), "{printed}");
    // Run where there is no node_modules at all: the packages load from the embedded node_modules.
    std::fs::remove_dir_all(root.join("node_modules")).unwrap();
    let exe = root.join(exe_name("app"));
    let stdout = run_ok(&exe, &home.root, &home, &[]);
    assert_eq!(line(&stdout, "got"), "a+x,b");
    assert_eq!(home.everything(), Vec::<String>::new());
    let (_, payload) = xmas_runtime::pack::read_payload(&exe).unwrap().unwrap();
    let (_, names) = xmas_runtime::pack::list_payload(&payload).unwrap();
    let mut carried: Vec<&str> = names
        .iter()
        .filter_map(|n| n.strip_prefix("node_modules/"))
        .filter_map(|n| n.split('/').next())
        .collect();
    carried.dedup();
    assert_eq!(carried, ["dep-a", "dep-x"]);
    std::fs::remove_dir_all(root).ok();
}

// ─── stubs ────────────────────────────────────────────────────────────────────

/// A gzip'd tar holding `<dir>/<name>`.
fn tar_gz(dir: &str, name: &str, data: &[u8]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    tar.append_data(&mut header, format!("{dir}/{name}"), data).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

/// A zip holding `<dir>/<name>`, stored.
fn zip(dir: &str, name: &str, data: &[u8]) -> Vec<u8> {
    let name = format!("{dir}/{name}");
    let mut out = Vec::new();
    out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(data);
    let central = out.len();
    out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    let size = out.len() - central;
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&(central as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// The first bytes of an executable for `target`: enough header for its format to be read.
fn fake_binary(target: &str) -> Vec<u8> {
    let mut bytes = vec![0u8; 512];
    match target {
        "x86_64-pc-windows-msvc" => {
            bytes[..2].copy_from_slice(b"MZ");
            bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
            bytes[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        }
        "aarch64-apple-darwin" => {
            bytes[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
            bytes[4..8].copy_from_slice(&0x0100_000cu32.to_le_bytes());
        }
        "aarch64-unknown-linux-gnu" => {
            bytes[..4].copy_from_slice(b"\x7fELF");
            bytes[18..20].copy_from_slice(&0xb7u16.to_le_bytes());
        }
        _ => unreachable!(),
    }
    bytes
}

/// A release directory for `tag`, as release.yml publishes one: an archive per target and build,
/// and SHA256SUMS.
fn fake_release(dir: &Path, tag: &str, targets: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    let mut sums = String::new();
    for target in targets {
        for build in ["full-embed", "small-embed"] {
            let stem = format!("xmas-{build}-{tag}-{target}");
            let (file, bytes) = if target.contains("windows") {
                (format!("{stem}.zip"), zip(&stem, "xmas.exe", &fake_binary(target)))
            } else {
                (format!("{stem}.tar.gz"), tar_gz(&stem, "xmas", &fake_binary(target)))
            };
            sums.push_str(&format!("{}  {file}\n", xmas_runtime::pack::sha256_hex(&bytes)));
            std::fs::write(dir.join(file), bytes).unwrap();
        }
    }
    std::fs::write(dir.join("SHA256SUMS"), sums).unwrap();
}

#[test]
fn target_downloads_the_platforms_stub_checks_it_and_caches_it() {
    let root = scratch("target");
    let home = Home::new(&root);
    let release = root.join("release");
    let targets = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "aarch64-unknown-linux-gnu"];
    fake_release(&release, "v9.9.9", &targets);
    write(&root, "main.ts", "console.log('hi');\n");
    let cache = root.join("cache");

    let compile_for = |target: &str, extra: &[&str]| {
        let mut command = xmas();
        command
            .current_dir(&root)
            .args(["compile", "main.ts", "--target", target, "--release", "v9.9.9"])
            .args(extra)
            .env("XMAS_RELEASE_BASE", &release)
            .env("XMAS_CACHE_DIR", &cache);
        home.apply(&mut command);
        command.env("XMAS_CACHE_DIR", &cache).output().unwrap()
    };
    for target in targets {
        let output = compile_for(target, &[]);
        assert!(output.status.success(), "{target}: {:?}", text(&output));
        let exe = root.join(if target.contains("windows") { "main.exe" } else { "main" });
        let bytes = std::fs::read(&exe).unwrap();
        assert_eq!(xmas_runtime::stubs::target_of(&bytes), Some(target));
        let (_, payload) = xmas_runtime::pack::read_payload(&exe).unwrap().unwrap();
        let (index, names) = xmas_runtime::pack::list_payload(&payload).unwrap();
        assert_eq!(index.entry, "main.js");
        assert_eq!(names, ["main.js"]);
        std::fs::remove_file(&exe).unwrap();
    }
    let cached = cache.join("stubs/v9.9.9/x86_64-pc-windows-msvc/full-embed/xmas.exe");
    assert!(cached.is_file());
    // small-embed is asked for by name.
    let output = compile_for("aarch64-apple-darwin", &["--stub", "small"]);
    assert!(output.status.success(), "{:?}", text(&output));
    assert!(cache.join("stubs/v9.9.9/aarch64-apple-darwin/small-embed/xmas").is_file());

    // From the cache: the release can be gone.
    std::fs::remove_dir_all(&release).unwrap();
    let output = compile_for("x86_64-pc-windows-msvc", &[]);
    assert!(output.status.success(), "{:?}", text(&output));

    // A checksum that does not match is refused, and nothing is cached.
    fake_release(&release, "v9.9.9", &["aarch64-unknown-linux-gnu"]);
    std::fs::remove_dir_all(&cache).unwrap();
    let sums = std::fs::read_to_string(release.join("SHA256SUMS")).unwrap();
    std::fs::write(release.join("SHA256SUMS"), sums.replacen(|c: char| c.is_ascii_hexdigit(), "0", 8)).unwrap();
    let output = compile_for("aarch64-unknown-linux-gnu", &[]);
    assert!(!output.status.success());
    assert!(text(&output).1.contains("SHA256SUMS says"), "{:?}", text(&output));
    assert!(!cache.join("stubs/v9.9.9/aarch64-unknown-linux-gnu").join("full-embed/xmas").exists());
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn the_small_stub_refuses_a_program_that_uses_ffi() {
    let root = scratch("ffi");
    let home = Home::new(&root);
    let release = root.join("release");
    fake_release(&release, "v9.9.9", &["aarch64-unknown-linux-gnu"]);
    write(&root, "main.ts", "import { dlopen } from 'xmas:ffi';\nconsole.log(typeof dlopen);\n");
    let mut command = xmas();
    command
        .current_dir(&root)
        .args(["compile", "main.ts", "--stub", "small", "--target", "aarch64-unknown-linux-gnu", "--release", "v9.9.9"])
        .env("XMAS_RELEASE_BASE", &release);
    home.apply(&mut command);
    let output = command.env("XMAS_CACHE_DIR", root.join("cache")).output().unwrap();
    assert!(!output.status.success());
    assert!(text(&output).1.contains("small-embed build does not have"), "{:?}", text(&output));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn without_a_release_it_falls_back_to_itself_and_says_so_loudly() {
    let root = scratch("fallback");
    let home = Home::new(&root);
    write(&root, "main.ts", "console.log('fell back');\n");
    let mut command = xmas();
    command
        .current_dir(&root)
        .args(["compile", "main.ts", "-o", "app"])
        .env("XMAS_RELEASE_BASE", root.join("no-such-release"));
    home.apply(&mut command);
    let output = command.env("XMAS_CACHE_DIR", root.join("cache")).output().unwrap();
    let (stdout, stderr) = text(&output);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stderr.contains("WILL BE LARGER") && stderr.contains("--stub"), "{stderr}");
    let stdout = run_ok(&root.join(exe_name("app")), &root, &home, &[]);
    assert_eq!(stdout.trim(), "fell back");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_stub_for_another_platform_is_refused_for_this_one() {
    let root = scratch("mismatch");
    let home = Home::new(&root);
    let foreign = if cfg!(windows) { "aarch64-apple-darwin" } else { "x86_64-pc-windows-msvc" };
    std::fs::write(root.join("stub"), fake_binary(foreign)).unwrap();
    write(&root, "main.ts", "console.log(1);\n");
    let mut command = xmas();
    command.current_dir(&root).args(["compile", "main.ts", "--stub", "stub", "--target", "aarch64-unknown-linux-gnu"]);
    home.apply(&mut command);
    let output = command.output().unwrap();
    assert!(!output.status.success());
    assert!(text(&output).1.contains("not aarch64-unknown-linux-gnu"), "{:?}", text(&output));
    // Without --target, the stub's own header names the platform.
    let mut command = xmas();
    command.current_dir(&root).args(["compile", "main.ts", "--stub", "stub", "-o", "out"]);
    home.apply(&mut command);
    let output = command.output().unwrap();
    assert!(output.status.success(), "{:?}", text(&output));
    assert!(text(&output).0.contains(foreign), "{:?}", text(&output));
    std::fs::remove_dir_all(root).ok();
}
