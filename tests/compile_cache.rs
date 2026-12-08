//! The transpile cache in `node_modules/.xmas/compile`, end to end through the binary.
//!
//! `XMAS_COMPILE_CACHE_TRACE` prints one `compile <path>` line each time oxc runs (each time the
//! `COMPILES` counter goes up) and one `hit <path>` line each time the cache answered instead, so
//! a run's stderr says exactly how much it compiled.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xmas-compile-cache-{name}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn xmas(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xmas"));
    cmd.current_dir(dir)
        .args(args)
        .env("XMAS_COMPILE_CACHE_TRACE", "1")
        .env_remove("XMAS_COMPILE_CACHE")
        .stdin(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xmas");
    assert!(
        out.status.success(),
        "xmas {args:?} failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// How many times oxc ran, and how many times the cache answered.
fn counts(out: &Output) -> (usize, usize) {
    let err = String::from_utf8_lossy(&out.stderr);
    let compiles = err
        .lines()
        .filter(|l| l.starts_with("xmas compile-cache: compile "))
        .count();
    let hits = err
        .lines()
        .filter(|l| l.starts_with("xmas compile-cache: hit "))
        .count();
    (compiles, hits)
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(dir.join("node_modules/.xmas/compile")) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "xcc"))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// A small program: a .ts entry, a .ts module and a .tsx view.
fn project(name: &str) -> PathBuf {
    let dir = scratch(name);
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    write(
        &dir,
        "main.ts",
        "import { add } from './lib.ts';\n\
         import { view } from './view.tsx';\n\
         const n: number = add(2, 3);\n\
         console.log(n, view());\n",
    );
    write(
        &dir,
        "lib.ts",
        "export function add(a: number, b: number): number { return a + b; }\n",
    );
    write(
        &dir,
        "view.tsx",
        "const h = (tag: string, _p: unknown, ...kids: unknown[]) => `<${tag}>${kids.join('')}</${tag}>`;\n\
         const myh = (tag: string, _p: unknown, ...kids: unknown[]) => `[${tag}:${kids.join('')}]`;\n\
         void myh;\n\
         export function view(): string { return <b>hi</b>; }\n",
    );
    dir
}

#[test]
fn the_second_run_compiles_nothing_and_prints_the_same() {
    let dir = project("second");
    let first = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(
        counts(&first),
        (3, 0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(stdout(&first), "5 <b>hi</b>\n");
    assert_eq!(entries(&dir).len(), 3);

    let second = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(
        counts(&second),
        (0, 3),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(stdout(&second), stdout(&first));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edited_source_is_compiled_again() {
    let dir = project("edit");
    xmas(&dir, &["main.ts"], &[]);
    write(
        &dir,
        "lib.ts",
        "export function add(a: number, b: number): number { return a * b; }\n",
    );
    let after = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(counts(&after), (1, 2));
    assert_eq!(stdout(&after), "6 <b>hi</b>\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_tsconfig_jsx_setting_is_compiled_again() {
    let dir = project("tsconfig");
    xmas(&dir, &["main.ts"], &[]);
    write(
        &dir,
        "tsconfig.json",
        r#"{ "compilerOptions": { "jsx": "react", "jsxFactory": "myh" } }"#,
    );
    let after = xmas(&dir, &["main.ts"], &[]);
    // Only the .tsx file reads the JSX settings, so only it is compiled again.
    assert_eq!(counts(&after), (1, 2));
    assert_eq!(stdout(&after), "5 [b:hi]\n");
    let again = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(counts(&again), (0, 3));
    assert_eq!(stdout(&again), "5 [b:hi]\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_environment_is_read_fresh_and_never_cached() {
    let dir = scratch("env");
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    write(
        &dir,
        "main.ts",
        "const v: string | undefined = import.meta.env.XMAS_CC_PROBE;\n\
         console.log(v, import.meta.main);\n",
    );
    let first = xmas(&dir, &["main.ts"], &[("XMAS_CC_PROBE", "first-value-7f3a")]);
    assert_eq!(stdout(&first), "first-value-7f3a true\n");
    let second = xmas(
        &dir,
        &["main.ts"],
        &[("XMAS_CC_PROBE", "second-value-91c2")],
    );
    assert_eq!(counts(&second), (0, 1));
    assert_eq!(stdout(&second), "second-value-91c2 true\n");
    let stored = entries(&dir);
    assert_eq!(stored.len(), 1);
    for entry in stored {
        let bytes = std::fs::read(entry).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("first-value-7f3a") && !text.contains("second-value-91c2"));
        assert!(
            text.contains("import.meta"),
            "the cached code is the code before import.meta is filled in"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_node_modules_nothing_is_written_anywhere() {
    let dir = scratch("loose");
    let home = scratch("home");
    write(&dir, "a.ts", "const x: number = 1; console.log(x);\n");
    let env = [
        ("HOME", home.to_str().unwrap()),
        ("USERPROFILE", home.to_str().unwrap()),
    ];
    let out = xmas(&dir, &["a.ts"], &env);
    assert_eq!(stdout(&out), "1\n");
    let err = String::from_utf8_lossy(&out.stderr);
    // A node_modules in one of the temp directory's ancestors would be a legitimate cache; only
    // assert what is true either way, and the "off" line when there is none.
    if err.contains("off (no node_modules") {
        assert_eq!(counts(&out), (1, 0));
        let again = xmas(&dir, &["a.ts"], &env);
        assert_eq!(counts(&again), (1, 0));
    }
    assert!(!dir.join("node_modules").exists());
    assert_eq!(
        std::fs::read_dir(&home).unwrap().count(),
        0,
        "nothing in the home directory"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_switch_turns_it_off() {
    let dir = project("off");
    let env = [("XMAS_COMPILE_CACHE", "0")];
    let first = xmas(&dir, &["main.ts"], &env);
    let second = xmas(&dir, &["main.ts"], &env);
    assert_eq!(counts(&first), (3, 0));
    assert_eq!(counts(&second), (3, 0));
    assert_eq!(stdout(&second), "5 <b>hi</b>\n");
    assert!(!dir.join("node_modules/.xmas").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_read_only_node_modules_runs_and_stores_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = project("readonly");
    let nm = dir.join("node_modules");
    std::fs::set_permissions(&nm, std::fs::Permissions::from_mode(0o555)).unwrap();
    // root writes anyway; the property is then not observable from here.
    let probe = nm.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(&nm, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let first = xmas(&dir, &["main.ts"], &[]);
    let second = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(stdout(&first), "5 <b>hi</b>\n");
    assert_eq!(stdout(&second), "5 <b>hi</b>\n");
    assert_eq!(counts(&second), (3, 0));
    assert!(!nm.join(".xmas").exists());

    // A cache directory that exists but cannot be written to is the same: read what is there, add nothing.
    std::fs::set_permissions(&nm, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(nm.join(".xmas/compile")).unwrap();
    std::fs::set_permissions(
        nm.join(".xmas/compile"),
        std::fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    let third = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(stdout(&third), "5 <b>hi</b>\n");
    assert_eq!(entries(&dir).len(), 0);
    std::fs::set_permissions(
        nm.join(".xmas/compile"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn damaged_entries_are_rebuilt() {
    let dir = project("damaged");
    let first = xmas(&dir, &["main.ts"], &[]);
    let stored = entries(&dir);
    assert_eq!(stored.len(), 3);
    // One cut short, one scribbled on, one emptied.
    let bytes = std::fs::read(&stored[0]).unwrap();
    std::fs::write(&stored[0], &bytes[..bytes.len() / 2]).unwrap();
    let mut bytes = std::fs::read(&stored[1]).unwrap();
    let last = bytes.len() - 2;
    bytes[last] ^= 0x20;
    std::fs::write(&stored[1], &bytes).unwrap();
    std::fs::write(&stored[2], b"").unwrap();

    let second = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(
        counts(&second),
        (3, 0),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(stdout(&second), stdout(&first));
    let third = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(counts(&third), (0, 3));
    assert_eq!(stdout(&third), stdout(&first));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_processes_share_one_cache() {
    let dir = scratch("concurrent");
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    let mut main = String::new();
    let mut expected = 0;
    for i in 0..40 {
        // Big enough that a torn write would be easy to catch.
        let filler = format!("export const pad{i}: string = '{}';\n", "x".repeat(4000));
        write(
            &dir,
            &format!("m{i}.ts"),
            &format!("{filler}export const v{i}: number = {i};\n"),
        );
        main.push_str(&format!("import {{ v{i} }} from './m{i}.ts';\n"));
        expected += i;
    }
    main.push_str(&format!(
        "console.log({});\n",
        (0..40)
            .map(|i| format!("v{i}"))
            .collect::<Vec<_>>()
            .join(" + ")
    ));
    write(&dir, "main.ts", &main);

    for round in 0..2 {
        let children: Vec<_> = (0..8)
            .map(|_| {
                Command::new(env!("CARGO_BIN_EXE_xmas"))
                    .current_dir(&dir)
                    .arg("main.ts")
                    .env("XMAS_COMPILE_CACHE_TRACE", "1")
                    .env_remove("XMAS_COMPILE_CACHE")
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for child in children {
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "round {round}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(stdout(&out), format!("{expected}\n"));
            assert!(!String::from_utf8_lossy(&out.stderr).contains("bad entry"));
        }
    }
    let last = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(counts(&last), (0, 41));
    let leftovers = std::fs::read_dir(dir.join("node_modules/.xmas/compile"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
        .count();
    assert_eq!(leftovers, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn xmas_test_workers_hit_the_cache() {
    let dir = scratch("testrun");
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    write(&dir, "helper.ts", "export const two: number = 2;\n");
    for name in ["a", "b", "c"] {
        write(
            &dir,
            &format!("{name}.test.ts"),
            "import { test, expect } from 'xmas:test';\n\
             import { two } from './helper.ts';\n\
             test('two', () => { const x: number = two; expect(x).toBe(2); });\n",
        );
    }
    let first = xmas(&dir, &["test"], &[]);
    // helper.ts plus three test files.
    assert_eq!(
        entries(&dir).len(),
        4,
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let before: Vec<_> = entries(&dir)
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().modified().unwrap())
        .collect();
    xmas(&dir, &["test"], &[]);
    let after: Vec<_> = entries(&dir)
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().modified().unwrap())
        .collect();
    assert_eq!(
        before, after,
        "no entry was rewritten: every worker read the cache"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_keeps_the_cache_and_clean_removes_it() {
    let dir = project("install");
    write(
        &dir,
        "package.json",
        r#"{ "name": "cc-install", "version": "1.0.0", "dependencies": {} }"#,
    );
    xmas(&dir, &["main.ts"], &[]);
    assert_eq!(entries(&dir).len(), 3);
    // A stray directory is what prune is for; .xmas sits next to it and must survive.
    std::fs::create_dir_all(dir.join("node_modules/not-a-dependency")).unwrap();
    xmas(&dir, &["install"], &[]);
    assert!(
        !dir.join("node_modules/not-a-dependency").exists(),
        "install pruned"
    );
    assert_eq!(
        entries(&dir).len(),
        3,
        "install left the compile cache alone"
    );
    let again = xmas(&dir, &["main.ts"], &[]);
    assert_eq!(counts(&again), (0, 3));

    xmas(&dir, &["clean"], &[]);
    assert!(!dir.join("node_modules").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
