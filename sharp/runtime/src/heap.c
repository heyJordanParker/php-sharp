/* C's functions for memory, as the runtime's own allocator answers them. musl and the C libraries of a native program
 * then take their memory where the program does, and it links no second allocator. */

#include <errno.h>
#include <stddef.h>

void *mi_malloc(size_t size);
void *mi_calloc(size_t count, size_t size);
void *mi_realloc(void *held, size_t size);
void *mi_malloc_aligned(size_t size, size_t alignment);
void mi_free(void *held);
size_t mi_usable_size(const void *held);

void *malloc(size_t size) {
    return mi_malloc(size);
}

void *calloc(size_t count, size_t size) {
    return mi_calloc(count, size);
}

void *realloc(void *held, size_t size) {
    return mi_realloc(held, size);
}

void free(void *held) {
    mi_free(held);
}

void *aligned_alloc(size_t alignment, size_t size) {
    return mi_malloc_aligned(size, alignment);
}

void *memalign(size_t alignment, size_t size) {
    return mi_malloc_aligned(size, alignment);
}

int posix_memalign(void **held, size_t alignment, size_t size) {
    if (alignment < sizeof(void *) || (alignment & (alignment - 1)) != 0) {
        return EINVAL;
    }
    void *made = mi_malloc_aligned(size, alignment);
    if (made == NULL) {
        return ENOMEM;
    }
    *held = made;

    return 0;
}

size_t malloc_usable_size(void *held) {
    return mi_usable_size(held);
}
