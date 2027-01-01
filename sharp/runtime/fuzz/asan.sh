#!/usr/bin/env bash
# Builds a fuzzer so that AddressSanitizer sees each piece of memory: `asan.sh <binary>` writes
# sharp/build/fuzz/asan/<target>/debug/<binary>. The runtime's heap keeps its free pieces in lists of its own, which the
# sanitizer can't see into, so while it builds, src/heap.rs asks the system for each piece. Run `. env.sh` first.
set -euo pipefail
heap="$(git rev-parse --show-toplevel)/sharp/runtime/src/heap.rs"
kept="$(mktemp "$CARGO_TARGET_DIR/heap.XXXXXX")"
cp -p "$heap" "$kept"
trap 'cp -p "$kept" "$heap" && rm "$kept"' EXIT
python3 - "$heap" <<'PY'
import re, sys
path = sys.argv[1]
text = open(path).read()
def body(signature, written):
    global text
    start = text.index("{", text.index(signature))
    depth, end = 0, start
    while True:
        depth += {"{": 1, "}": -1}.get(text[end], 0)
        end += 1
        if depth == 0:
            break
    text = text[:start] + "{ " + written + " }" + text[end:]
text += """
/// What a list gives is as large as its pieces, and the values write a whole word past their last byte there.
fn piece(size: usize) -> usize {
    if is_piece(size) { size_of_bin(bin_of(size)) } else { size }
}

fn rounded(layout: Layout) -> usize {
    match source(layout) {
        Source::Piece(size) => piece(size),
        _ => layout.size(),
    }
}

unsafe extern "C" {
    #[cfg_attr(target_os = "linux", link_name = "malloc_usable_size")]
    fn malloc_size(memory: *const c_void) -> usize;
}

/// A piece given back with another size than it was given for goes to the wrong list.
unsafe fn freed(memory: *mut c_void, size: usize) {
    let given = unsafe { malloc_size(memory) };
    if given != size {
        eprintln!("ERROR: memory of {given} bytes is given back as {size} bytes");
        unsafe { memory.cast::<u8>().add(given).read_volatile() };
    }
    unsafe { libc::free(memory) };
}
"""
body("pub extern \"C\" fn sharp_allocate(size: usize)", "unsafe { libc::malloc(piece(size)).cast() }")
body("pub unsafe extern \"C\" fn sharp_free(object: *mut u8, size: usize)", "unsafe { freed(object.cast(), piece(size)) }")
body("unsafe fn alloc(&self, layout: Layout)", "if layout.align() > 16 { return unsafe { std::alloc::System.alloc(layout) }; } unsafe { libc::malloc(rounded(layout)).cast() }")
body("unsafe fn alloc_zeroed(&self, layout: Layout)", "if layout.align() > 16 { return unsafe { std::alloc::System.alloc_zeroed(layout) }; } unsafe { libc::calloc(1, rounded(layout)).cast() }")
body("unsafe fn dealloc(&self, memory: *mut u8, layout: Layout)", "if layout.align() > 16 { return unsafe { std::alloc::System.dealloc(memory, layout) }; } unsafe { freed(memory.cast(), rounded(layout)) }")
body("unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize)", "unsafe { let moved = self.alloc(Layout::from_size_align_unchecked(size, layout.align())); moved.copy_from_nonoverlapping(memory, size.min(layout.size())); self.dealloc(memory, layout); moved }")
open(path, "w").write(text)
PY
target="$(rustc -vV | sed -n 's/^host: //p')"
RUSTFLAGS="$RUSTFLAGS -Zsanitizer=address -Aunused" cargo +"$(rustup toolchain list | sed -n 's/^\(nightly[^ ]*\).*/\1/p' | head -1)" build \
  --quiet --target "$target" --target-dir "$CARGO_TARGET_DIR/asan" --bin "$1"
