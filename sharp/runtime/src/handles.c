/* PHP's numbers of its objects: 1 and up, and the last one an object gave back is the next one taken. The numbers no
 * object gave back come from one counter of the process, `sharp_handles_last`. Compiled code reads and writes this list
 * itself, so it is C's thread local, which compiled code can name. Its layout is
 * `value::HANDLES`. */

#include <stdint.h>
#include <stdlib.h>

struct sharp_handles {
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

/* Makes room in the list for one more number given back. */
void sharp_handles_grow_list(struct sharp_handles *list) {
    uint32_t room = list->room == 0 ? 64 : list->room * 2;
    uint32_t *back = realloc(list->back, (size_t)room * sizeof(uint32_t));
    if (back == NULL) {
        abort();
    }
    list->back = back;
    list->room = room;
}

/* The same for this thread's list, which compiled code calls. */
void sharp_handles_grow(void) {
    sharp_handles_grow_list(&sharp_handles);
}
