//! End to end, through the built binary: `xmas test` on a file that slices a 19,670,425-element
//! array, the size at which eta's CI saw the engine abort the whole test process with
//! `index out of bounds: the len is 19670425 but the index is 19670425` (quickjs-oxide's
//! `Array.prototype.slice` fast path wrote past the 65,536 slots `ArrayCreate` reserves). On a heap
//! where that write did not reach the end, the slice silently lost its last element instead.
//!
//! The source array and its slice are two ranges of about 25 million slots each, beside what
//! growing the source left behind: more than the default 512 MB cap, so the run gets 2 GB.

use std::process::{Command, Stdio};

#[test]
fn xmas_test_slices_19_670_425_elements_without_losing_one() {
    let dir = std::env::temp_dir().join(format!("xmas-array-slice-large-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("slice.test.js"),
        "import { test, expect } from 'xmas:test';
         test('slice of 19670425', () => {
           const n = 19670425;
           const big = new Array(n).fill(1);
           big[0] = 'first'; big[65536] = 'reserve'; big[n - 1] = 'last';
           const cut = big.slice(1);
           expect([cut.length, cut[0], cut[65535], cut[cut.length - 1]])
             .toEqual([n - 1, 1, 'reserve', 'last']);
           expect(cut.includes(undefined)).toBe(false);
           expect(cut.indexOf('last')).toBe(n - 2);
           expect([big.length, big[0], big[n - 1]]).toEqual([n, 'first', 'last']);
         });",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_xmas"))
        .args(["test", "--timeout", "300000"])
        .current_dir(&dir)
        .env("XMAS_MAX_HEAP_MB", "2048")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "xmas test failed ({:?})\n--- stdout\n{stdout}\n--- stderr\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("1 pass") && stdout.contains("0 fail"),
        "{stdout}\n{stderr}"
    );
}
