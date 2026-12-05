//! A `.ts` file reached through `std::fs::canonicalize` runs as TypeScript, with a `file:///` URL.
//!
//! On windows canonicalize answers `\\?\D:\...`; that prefix once reached the module's name as
//! `//?/D:/...`, the compiler cut the name at its `?`, found no extension and ran every `.ts` file as
//! JS (`SyntaxError: expecting ';'` at the first type annotation), and `import.meta.url` came out as
//! `file:////?/D:/...`. The checks hold on every platform; on windows the path handed in really
//! carries the prefix.
mod common;

use common::tree;
use xmas_runtime::host::Host;
use xmas_runtime::testkit::Harness;
use xmas_runtime::testrun::{Options, run_file};

const TEST_FILE: &str = "import { test, expect } from 'xmas:test';
interface Point { x: number }
const p: Point = { x: 1 };
const url: string = import.meta.url;
test('typescript is erased and the url is a file url', () => {
  expect(p.x as number).toBe(1);
  expect(url.startsWith('file:///')).toBe(true);
  expect(url.includes('?')).toBe(false);
  expect(url.endsWith('/a.test.ts')).toBe(true);
});
";

fn canonical(name: &str, body: &str) -> std::path::PathBuf {
    let dir = tree(&[(name, body)]);
    let path = std::fs::canonicalize(dir.join(name)).expect("canonical");
    #[cfg(windows)]
    assert!(
        path.to_string_lossy().starts_with(r"\\?\"),
        "canonicalize was expected to give a verbatim path: {}",
        path.display()
    );
    path
}

#[test]
fn a_canonical_test_file_runs_as_typescript() {
    let path = canonical("a.test.ts", TEST_FILE);
    let r = run_file(&path, &Options::default(), Host::capture());
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!((r.pass, r.fail), (1, 0));
}

#[test]
fn a_canonical_module_has_a_plain_file_url() {
    let path = canonical(
        "m.ts",
        "type T = string;\nexport const url: T = import.meta.url;\nexport const file: T = import.meta.filename;\n",
    );
    let mut h = Harness::with_modules();
    h.eval("globalThis.out = undefined;").expect("eval");
    let namespace = h
        .import_file(&path)
        .expect("a .ts module compiles as TypeScript");
    let url = h.property(&namespace, "url").expect("url");
    let url = xmas_runtime::testkit::text_of(&url).expect("a string");
    assert!(url.starts_with("file:///"), "{url}");
    assert!(!url.contains('?'), "{url}");
    assert!(url.ends_with("/m.ts"), "{url}");
    let file = h.property(&namespace, "file").expect("filename");
    let file = xmas_runtime::testkit::text_of(&file).expect("a string");
    assert!(!file.contains('?'), "{file}");
}
