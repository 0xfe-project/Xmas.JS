# TinyCC in xmas

The C compiler behind `xmas:ffi`'s `cc()` (see `runtime/docs/ffi.md`). Built by `runtime/build.rs`
into the libc build only, as one translation unit (`runtime/src/modules/ffi_cc.c` includes
`libtcc.c` with `ONE_SOURCE`), for the target xmas is built for: x86_64 or arm64, on Linux, macOS
(Mach-O) or Windows (PE).

- **Source:** [oven-sh/tinycc](https://github.com/oven-sh/tinycc), the fork Bun builds its `cc()`
  from, at `05f0fafaa3be31e31d7b4b5c17dc60f62c991171` (upstream mob `a338258d`, 2026-06-13, plus
  Bun's fixes for macOS arm64 and Windows).
- **What is here:** only the files a native x86_64/arm64 libtcc needs. Tests, the `tcc` driver, the
  other targets, `lib/` (libtcc1) and `win32/` are left out.
- **`tccdefs_.h`** is generated, not edited: `include/tccdefs.h` run through tcc's own `c2str`
  (`gcc -DC2STR conftest.c -o c2str && ./c2str include/tccdefs.h tccdefs_.h`). It is
  target-independent: the platform macros in it are tested when tcc is compiled.
- **`config.h`** is written by `build.rs`: predefined macros compiled in, no backtraces, no bounds
  checking, no libtcc1.

## Changes

One line, in `tccelf.c` (`relocate_syms`), marked `xmas:`. `-nostdlib` normally also turns off
`tcc -run`'s lookup of undefined symbols in the running process; with `nostdlib == 2` (which
`xmas_tcc_nostdlib` in `ffi_cc.c` sets on Linux and macOS) the lookup stays on, so compiled code can
call the C library xmas already has loaded, while nothing is searched for on disk.

## Licence

TinyCC is under the GNU Lesser General Public License 2.1 (`COPYING`; see `RELICENSING` for the
files whose authors also allow other terms). It is linked statically into the libc build of xmas
(the `xmas-libc-*` release assets). The default build does not contain it.
