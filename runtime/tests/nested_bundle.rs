#![cfg(feature = "compile")]

use xmas_runtime::{bundle::Options, run_bundle};

#[tokio::test(flavor = "current_thread")]
async fn bundle_inside_embedding_runtime() {
    let root = std::env::temp_dir().join(format!("xmas-nested-bundle-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let entry = root.join("entry.ts");
    std::fs::write(&entry, "const n: number = 42; console.log(n)").unwrap();
    let output = run_bundle(&Options {
        entries: vec![entry],
        out_dir: root.join("dist"),
        ..Options::default()
    }).unwrap();
    assert!(std::fs::read_to_string(&output.entries[0]).unwrap().contains("42"));
    std::fs::remove_dir_all(root).unwrap();
}
