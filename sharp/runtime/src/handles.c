/* PHP's numbers of its objects: 1 and up, and the last one an object gave back is the next one taken. Compiled code
 * reads and writes this list itself, so it is C's thread local, which compiled code can name. Its layout is
 * `value::HANDLES`. */

#include <stdint.h>
#include <stdlib.h>

struct sharp_handles {
    uint32_t last;
    /* How many numbers objects gave back, and how many `back` has room for. */
    uint32_t count;
    uint32_t room;
    uint32_t *back;
};

_Thread_local struct sharp_handles sharp_handles;

/* This thread's list, for Rust, which names no thread local of C's. */
struct sharp_handles *sharp_handles_here(void) {
    return &sharp_handles;
}

/* Makes room for one more number given back. */
void sharp_handles_grow(void) {
    uint32_t room = sharp_handles.room == 0 ? 64 : sharp_handles.room * 2;
    uint32_t *back = realloc(sharp_handles.back, (size_t)room * sizeof(uint32_t));
    if (back == NULL) {
        abort();
    }
    sharp_handles.back = back;
    sharp_handles.room = room;
}
