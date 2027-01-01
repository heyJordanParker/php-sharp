#include <cpuid.h>
#include <immintrin.h>
#include <stddef.h>
#include <stdint.h>

#include "stringzilla/compare.h"

size_t __x86_data_cache_size = 24 * 1024;
size_t __x86_data_cache_size_half = 12 * 1024;
size_t __x86_shared_cache_size = 4096 * 1024;
size_t __x86_shared_cache_size_half = 2048 * 1024;

void __memcpy_chk_fail(void) { __builtin_trap(); }
void __memset_chk_fail(void) { __builtin_trap(); }

void *sharp_bionic_memmove(void *to, const void *from, size_t length);

/* Reads four vectors that are `step` bytes from each other, to write them later. */
#define READ_FOUR(vector, load, from, step) \
    vector first = load((const void *)(from)), second = load((const void *)((from) + (step))); \
    vector third = load((const void *)((from) + 2 * (step))), fourth = load((const void *)((from) + 3 * (step)));
#define WRITE_FOUR(store, to, step) { \
        store((void *)(to), first), store((void *)((to) + (step)), second); \
        store((void *)((to) + 2 * (step)), third), store((void *)((to) + 3 * (step)), fourth); \
    }

/* Moves four vectors that are `step` bytes from each other, once all are read. */
#define MOVE_FOUR(vector, load, store, to, from, step) { \
        vector a = load((const void *)(from)), b = load((const void *)((from) + (step))); \
        vector c = load((const void *)((from) + 2 * (step))), d = load((const void *)((from) + 3 * (step))); \
        store((void *)(to), a), store((void *)((to) + (step)), b); \
        store((void *)((to) + 2 * (step)), c), store((void *)((to) + 3 * (step)), d); \
    }

/* Moves 512 bytes or more in vectors, from whichever end leaves each byte unread until it is moved. The four at the end
 * it reaches last are read first, and written last. */
#define WIDE_MOVE(name, target_name, vector, load, store_aligned, store) \
    __attribute__((target(target_name), optimize("no-ivopts"))) static void *name(void *to, const void *from, size_t length) { \
        enum { WIDTH = sizeof(vector) }; \
        char *start = to, *end = start + length; \
        const char *source = from, *source_end = source + length; \
        if ((size_t)(start - source) >= length) { \
            READ_FOUR(vector, load, source_end - WIDTH, -WIDTH) \
            vector one = load((const void *)source); \
            size_t skipped = WIDTH - ((uintptr_t)start & (WIDTH - 1)); \
            size_t at = skipped; \
            for (; at + 8 * WIDTH < length; at += 8 * WIDTH) { \
                MOVE_FOUR(vector, load, store_aligned, start + at, source + at, WIDTH) \
                MOVE_FOUR(vector, load, store_aligned, start + at + 4 * WIDTH, source + at + 4 * WIDTH, WIDTH) \
            } \
            if (at + 4 * WIDTH < length) MOVE_FOUR(vector, load, store_aligned, start + at, source + at, WIDTH) \
            WRITE_FOUR(store, end - WIDTH, -WIDTH) \
            store((void *)start, one); \
        } else { \
            READ_FOUR(vector, load, source, WIDTH) \
            vector one = load((const void *)(source_end - WIDTH)); \
            size_t left = length - ((uintptr_t)end & (WIDTH - 1)); \
            for (; left > 8 * WIDTH; left -= 8 * WIDTH) { \
                MOVE_FOUR(vector, load, store_aligned, start + left - WIDTH, source + left - WIDTH, -WIDTH) \
                MOVE_FOUR(vector, load, store_aligned, start + left - 5 * WIDTH, source + left - 5 * WIDTH, -WIDTH) \
            } \
            if (left > 4 * WIDTH) MOVE_FOUR(vector, load, store_aligned, start + left - WIDTH, source + left - WIDTH, -WIDTH) \
            store((void *)(end - WIDTH), one); \
            WRITE_FOUR(store, start, WIDTH) \
        } \
        return to; \
    }

WIDE_MOVE(move_avx2, "avx2", __m256i, _mm256_loadu_si256, _mm256_store_si256, _mm256_storeu_si256)
WIDE_MOVE(move_avx512, "avx512f", __m512i, _mm512_loadu_si512, _mm512_store_si512, _mm512_storeu_si512)

__attribute__((visibility("hidden"))) void *(*sharp_wide_move)(void *, const void *, size_t) = sharp_bionic_memmove;

static sz_ordering_t (*order)(sz_cptr_t, sz_size_t, sz_cptr_t, sz_size_t) = sz_order_serial;

__attribute__((constructor)) static void pick(void) {
    unsigned eax, ebx, ecx, edx, saved, high;
    if (!__get_cpuid(1, &eax, &ebx, &ecx, &edx)) return;
    if (ecx & bit_SSE4_2) order = sz_order_westmere;
    if (!(ecx & bit_OSXSAVE)) return;
    __asm__("xgetbv" : "=a"(saved), "=d"(high) : "c"(0));
    if (!__get_cpuid_count(7, 0, &eax, &ebx, &ecx, &edx)) return;
    if ((saved & 0x06) == 0x06 && (ebx & bit_AVX2)) {
        order = sz_order_haswell;
        sharp_wide_move = move_avx2;
    }
    if ((saved & 0xe6) == 0xe6 && (ebx & bit_AVX512F) && (ebx & bit_AVX512BW) && (ebx & bit_AVX512VL)) {
        order = sz_order_skylake;
        sharp_wide_move = move_avx512;
    }
}

int sharp_memcmp(const void *a, const void *b, size_t length) {
    return order((sz_cptr_t)a, length, (sz_cptr_t)b, length);
}
