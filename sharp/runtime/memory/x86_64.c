#include <cpuid.h>
#include <stddef.h>

#include "stringzilla/compare.h"

size_t __x86_data_cache_size = 24 * 1024;
size_t __x86_data_cache_size_half = 12 * 1024;
size_t __x86_shared_cache_size = 4096 * 1024;
size_t __x86_shared_cache_size_half = 2048 * 1024;

void __memcpy_chk_fail(void) { __builtin_trap(); }
void __memset_chk_fail(void) { __builtin_trap(); }

static sz_ordering_t (*order)(sz_cptr_t, sz_size_t, sz_cptr_t, sz_size_t) = sz_order_serial;

__attribute__((constructor)) static void pick(void) {
    unsigned eax, ebx, ecx, edx, saved, high;
    if (!__get_cpuid(1, &eax, &ebx, &ecx, &edx)) return;
    if (ecx & bit_SSE4_2) order = sz_order_westmere;
    if (!(ecx & bit_OSXSAVE)) return;
    __asm__("xgetbv" : "=a"(saved), "=d"(high) : "c"(0));
    if (!__get_cpuid_count(7, 0, &eax, &ebx, &ecx, &edx)) return;
    if ((saved & 0x06) == 0x06 && (ebx & bit_AVX2)) order = sz_order_haswell;
    if ((saved & 0xe6) == 0xe6 && (ebx & bit_AVX512F) && (ebx & bit_AVX512BW) && (ebx & bit_AVX512VL))
        order = sz_order_skylake;
}

int sharp_memcmp(const void *a, const void *b, size_t length) {
    return order((sz_cptr_t)a, length, (sz_cptr_t)b, length);
}
