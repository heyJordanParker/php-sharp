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

#define LOAD(from) _mm256_loadu_si256((const __m256i *)(from))
#define STORE(to, bytes) _mm256_storeu_si256((__m256i *)(to), bytes)
#define PLACE(to, bytes) _mm256_store_si256((__m256i *)(to), bytes)

// Moves 256 bytes or more over themselves, as a list does when an element goes in or out. The four blocks at the end the
// move reaches last are read before they are written over.
__attribute__((target("avx2"))) static void *shift(void *to, const void *from, size_t length) {
    char *into = to;
    const char *of = from;
    if (into < of) {
        const __m256i one = LOAD(of), a = LOAD(of + length - 128), b = LOAD(of + length - 96),
                      c = LOAD(of + length - 64), d = LOAD(of + length - 32);
        char *end = into + length;
        size_t past = 32 - ((size_t)into & 31);
        char *at = into + past;
        of += past;
        while (end - at > 128) {
            const __m256i e = LOAD(of), f = LOAD(of + 32), g = LOAD(of + 64), h = LOAD(of + 96);
            PLACE(at, e);
            PLACE(at + 32, f);
            PLACE(at + 64, g);
            PLACE(at + 96, h);
            at += 128;
            of += 128;
        }
        STORE(end - 128, a);
        STORE(end - 96, b);
        STORE(end - 64, c);
        STORE(end - 32, d);
        STORE(into, one);
    } else {
        const __m256i one = LOAD(of + length - 32), a = LOAD(of), b = LOAD(of + 32), c = LOAD(of + 64),
                      d = LOAD(of + 96);
        char *end = into + length;
        size_t past = (size_t)end & 31;
        char *at = end - past;
        of += length - past;
        while (at - into > 128) {
            const __m256i e = LOAD(of - 32), f = LOAD(of - 64), g = LOAD(of - 96), h = LOAD(of - 128);
            PLACE(at - 32, e);
            PLACE(at - 64, f);
            PLACE(at - 96, g);
            PLACE(at - 128, h);
            at -= 128;
            of -= 128;
        }
        STORE(into, a);
        STORE(into + 32, b);
        STORE(into + 64, c);
        STORE(into + 96, d);
        STORE(end - 32, one);
    }
    _mm256_zeroupper();
    return to;
}

void *(*sharp_shift)(void *, const void *, size_t) = sharp_bionic_memmove;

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
        sharp_shift = shift;
    }
    if ((saved & 0xe6) == 0xe6 && (ebx & bit_AVX512F) && (ebx & bit_AVX512BW) && (ebx & bit_AVX512VL))
        order = sz_order_skylake;
}

int sharp_memcmp(const void *a, const void *b, size_t length) {
    return order((sz_cptr_t)a, length, (sz_cptr_t)b, length);
}
