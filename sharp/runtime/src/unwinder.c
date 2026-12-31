/* What Rust's standard library asks of an unwinder, in a program that has none. Its panics end the program, so nothing
 * goes back over the stack, and the code for that, which the library brings along, never runs. Each is weak: a program
 * whose panics do go back over the stack, as a web program's do, links libunwind, whose own take the place of these. */

#include <stdint.h>
#include <stdlib.h>

#define NEVER __attribute__((weak, noreturn, cold))

/* The code of libunwind's `_URC_END_OF_STACK`: there is no frame to show. */
__attribute__((weak)) int _Unwind_Backtrace(void *each, void *passed) {
    (void) each;
    (void) passed;

    return 5;
}

NEVER void _Unwind_Resume(void *exception) {
    (void) exception;
    abort();
}

NEVER uintptr_t _Unwind_GetIP(void *context) {
    (void) context;
    abort();
}

NEVER uintptr_t _Unwind_GetIPInfo(void *context, int *before) {
    (void) context;
    (void) before;
    abort();
}

NEVER uintptr_t _Unwind_GetLanguageSpecificData(void *context) {
    (void) context;
    abort();
}

NEVER uintptr_t _Unwind_GetRegionStart(void *context) {
    (void) context;
    abort();
}

NEVER uintptr_t _Unwind_GetTextRelBase(void *context) {
    (void) context;
    abort();
}

NEVER uintptr_t _Unwind_GetDataRelBase(void *context) {
    (void) context;
    abort();
}

NEVER void _Unwind_SetGR(void *context, int index, uintptr_t value) {
    (void) context;
    (void) index;
    (void) value;
    abort();
}

NEVER void _Unwind_SetIP(void *context, uintptr_t value) {
    (void) context;
    (void) value;
    abort();
}
