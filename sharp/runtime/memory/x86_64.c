#include <cpuid.h>
#include <immintrin.h>
#include <stddef.h>

#include "stringzilla/compare.h"

size_t __x86_data_cache_size = 24 * 1024;
size_t __x86_data_cache_size_half = 12 * 1024;
size_t __x86_shared_cache_size = 4096 * 1024;
size_t __x86_shared_cache_size_half = 2048 * 1024;

void __memcpy_chk_fail(void) { __builtin_trap(); }
void __memset_chk_fail(void) { __builtin_trap(); }

void *sharp_bionic_memmove(void *to, const void *from, size_t length);

// Moves 256 bytes or more over themselves, as a list does when an element goes in or out, in blocks of the bytes that
// one register of the kind holds. The four blocks at the end the move reaches last are read before they are written over.
#define SHIFT(name, kind, block, loaded, stored, placed)                                                                  \
    __attribute__((target(kind))) static void *name(void *to, const void *from, size_t length) {                          \
        const size_t size = sizeof(block);                                                                                \
        char *into = to, *end = into + length;                                                                            \
        const char *of = from;                                                                                            \
        if (into < of) {                                                                                                  \
            const char *last = of + length - 4 * size;                                                                    \
            const block one = loaded((const void *)of), a = loaded((const void *)last),                                   \
                        b = loaded((const void *)(last + size)), c = loaded((const void *)(last + 2 * size)),             \
                        d = loaded((const void *)(last + 3 * size));                                                      \
            size_t past = size - ((size_t)into & (size - 1));                                                             \
            char *at = into + past;                                                                                       \
            const ptrdiff_t back = of - into;                                                                             \
            for (const char *stop = end - 4 * size; at < stop; at += 4 * size) {                                          \
                const block e = loaded((const void *)(at + back)), f = loaded((const void *)(at + back + size)),          \
                            g = loaded((const void *)(at + back + 2 * size)),                                             \
                            h = loaded((const void *)(at + back + 3 * size));                                             \
                placed((void *)at, e);                                                                                    \
                placed((void *)(at + size), f);                                                                           \
                placed((void *)(at + 2 * size), g);                                                                       \
                placed((void *)(at + 3 * size), h);                                                                       \
            }                                                                                                             \
            stored((void *)(end - 4 * size), a);                                                                          \
            stored((void *)(end - 3 * size), b);                                                                          \
            stored((void *)(end - 2 * size), c);                                                                          \
            stored((void *)(end - size), d);                                                                              \
            stored((void *)into, one);                                                                                    \
        } else {                                                                                                          \
            const block one = loaded((const void *)(of + length - size)), a = loaded((const void *)of),                   \
                        b = loaded((const void *)(of + size)), c = loaded((const void *)(of + 2 * size)),                 \
                        d = loaded((const void *)(of + 3 * size));                                                        \
            size_t past = (size_t)end & (size - 1);                                                                       \
            char *at = end - past;                                                                                        \
            const ptrdiff_t back = of - into;                                                                             \
            for (const char *stop = into + 4 * size; at > stop; at -= 4 * size) {                                         \
                const block e = loaded((const void *)(at + back - size)),                                                 \
                            f = loaded((const void *)(at + back - 2 * size)),                                             \
                            g = loaded((const void *)(at + back - 3 * size)),                                             \
                            h = loaded((const void *)(at + back - 4 * size));                                             \
                placed((void *)(at - size), e);                                                                           \
                placed((void *)(at - 2 * size), f);                                                                       \
                placed((void *)(at - 3 * size), g);                                                                       \
                placed((void *)(at - 4 * size), h);                                                                       \
            }                                                                                                             \
            stored((void *)into, a);                                                                                      \
            stored((void *)(into + size), b);                                                                             \
            stored((void *)(into + 2 * size), c);                                                                         \
            stored((void *)(into + 3 * size), d);                                                                         \
            stored((void *)(end - size), one);                                                                            \
        }                                                                                                                 \
        _mm256_zeroupper();                                                                                               \
        return to;                                                                                                        \
    }

SHIFT(shift, "avx2", __m256i, _mm256_loadu_si256, _mm256_storeu_si256, _mm256_store_si256)
SHIFT(shift_wide, "avx512f", __m512i, _mm512_loadu_si512, _mm512_storeu_si512, _mm512_store_si512)

void *(*sharp_shift)(void *, const void *, size_t) = sharp_bionic_memmove;

static sz_ordering_t (*order)(sz_cptr_t, sz_size_t, sz_cptr_t, sz_size_t) = sz_order_serial;

// Whether the processor has what the second copies of a program's functions use, as src/llvm/wide.rs of the compiler says.
char sharp_wide;

__attribute__((constructor)) static void pick(void) {
    unsigned eax, ebx, ecx, edx, saved, high;
    if (!__get_cpuid(1, &eax, &ebx, &ecx, &edx)) return;
    if (ecx & bit_SSE4_2) order = sz_order_westmere;
    if (!(ecx & bit_OSXSAVE)) return;
    __asm__("xgetbv" : "=a"(saved), "=d"(high) : "c"(0));
    const unsigned ecx_first = ecx;
    if (!__get_cpuid_count(7, 0, &eax, &ebx, &ecx, &edx)) return;
    if ((saved & 0x06) == 0x06 && (ebx & bit_AVX2)) {
        order = sz_order_haswell;
        sharp_shift = shift;
    }
    unsigned first, second, third, fourth;
    const unsigned every = bit_FMA | bit_MOVBE | bit_F16C | bit_POPCNT;
    if (sharp_shift == shift && (ecx_first & every) == every && (ebx & bit_BMI) && (ebx & bit_BMI2)
        && __get_cpuid(0x80000001, &first, &second, &third, &fourth) && (third & bit_LZCNT))
        sharp_wide = 1;
    if ((saved & 0xe6) == 0xe6 && (ebx & bit_AVX512F) && (ebx & bit_AVX512BW) && (ebx & bit_AVX512VL)) {
        order = sz_order_skylake;
        sharp_shift = shift_wide;
    }
}

int sharp_memcmp(const void *a, const void *b, size_t length) {
    return order((sz_cptr_t)a, length, (sz_cptr_t)b, length);
}
