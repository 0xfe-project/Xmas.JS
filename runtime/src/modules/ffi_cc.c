/* xmas:ffi's cc(): TinyCC, built as one translation unit, and the one thing xmas needs from it
 * that its public API does not give. See docs/ffi.md and third_party/tinycc/XMAS.md. */
#include "libtcc.c"

/* -nostdlib (no libtcc1, no C runtime, no library search) that still resolves an undefined symbol
 * from the running process, as `tcc -run` does: so C compiled by cc() can call the C library xmas
 * already has loaded. Windows has no such lookup in tcc; there the value is the plain -nostdlib. */
void xmas_tcc_nostdlib(TCCState *s)
{
#ifdef TCC_TARGET_PE
    s->nostdlib = 1;
#else
    s->nostdlib = 2;
#endif
}
