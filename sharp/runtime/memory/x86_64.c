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

/* Moves 512 bytes or more in vectors, from whichever end leaves each byte unread until it is moved. The four at the end
 * it reaches last are read first, and written last. */
#define WIDE_MOVE(name, target_name, vector, load, store_aligned, store) \
    __attribute__((target(target_name))) static void *name(void *to, const void *from, size_t length) { \
        enum { WIDTH = sizeof(vector) }; \
        char *start = to, *end = start + length; \
        const char *source = from, *source_end = source + length; \
        vector ends[4], one; \
        if ((size_t)(start - source) >= length) { \
            for (int at = 0; at < 4; at++) ends[at] = load((const void *)(source_end - WIDTH * (at + 1))); \
            one = load((const void *)source); \
            size_t skipped = WIDTH - ((uintptr_t)start & (WIDTH - 1)); \
            for (size_t at = skipped; at + 4 * WIDTH < length; at += 4 * WIDTH) { \
                vector a = load((const void *)(source + at)), b = load((const void *)(source + at + WIDTH)); \
                vector c = load((const void *)(source + at + 2 * WIDTH)), d = load((const void *)(source + at + 3 * WIDTH)); \
                store_aligned((void *)(start + at), a), store_aligned((void *)(start + at + WIDTH), b); \
                store_aligned((void *)(start + at + 2 * WIDTH), c), store_aligned((void *)(start + at + 3 * WIDTH), d); \
            } \
            for (int at = 0; at < 4; at++) store((void *)(end - WIDTH * (at + 1)), ends[at]); \
            store((void *)start, one); \
        } else { \
            for (int at = 0; at < 4; at++) ends[at] = load((const void *)(source + WIDTH * at)); \
            one = load((const void *)(source_end - WIDTH)); \
            for (size_t left = length - ((uintptr_t)end & (WIDTH - 1)); left > 4 * WIDTH; left -= 4 * WIDTH) { \
                vector a = load((const void *)(source + left - WIDTH)), b = load((const void *)(source + left - 2 * WIDTH)); \
                vector c = load((const void *)(source + left - 3 * WIDTH)), d = load((const void *)(source + left - 4 * WIDTH)); \
                store_aligned((void *)(start + left - WIDTH), a), store_aligned((void *)(start + left - 2 * WIDTH), b); \
                store_aligned((void *)(start + left - 3 * WIDTH), c), store_aligned((void *)(start + left - 4 * WIDTH), d); \
            } \
            store((void *)(end - WIDTH), one); \
            for (int at = 0; at < 4; at++) store((void *)(start + WIDTH * at), ends[at]); \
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
