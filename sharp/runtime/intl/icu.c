/* The functions of ICU that sharp/runtime calls, for a program that names one of PHP's functions that ICU answers. It
 * is an archive of its own, so no other program links ICU. The runtime's struct src/icu.rs `Icu` reads this table. */
#include <stddef.h>
#include <unicode/unorm2.h>
#include <unicode/ustring.h>
#include <unicode/utypes.h>

#ifdef SHARP_ICU_DATA
/* A program that links musl whole has ICU's data from the file Alpine's ICU reads at run time, and no start file that
 * defines what C++ registers its destructors with. */
__attribute__((visibility("hidden"))) void *__dso_handle = &__dso_handle;

#define TEXT_OF(name) #name
#define TEXT(name) TEXT_OF(name)
__asm__(".section .rodata\n.balign 16\n.globl " TEXT(U_ICUDATA_ENTRY_POINT) "\n" TEXT(U_ICUDATA_ENTRY_POINT)
	":\n.incbin \"" SHARP_ICU_DATA "\"\n.previous\n");
#endif

static const struct {
	void (*to_utf16)(void);
	void (*to_utf8)(void);
	void (*error_name)(void);
	void (*nfc)(void);
	void (*nfd)(void);
	void (*nfkc)(void);
	void (*nfkd)(void);
	void (*nfkc_casefold)(void);
	void (*normalize)(void);
	void (*is_normalized)(void);
} table = {
#define FUNCTION(name) ((void (*)(void))(name))
	FUNCTION(u_strFromUTF8),
	FUNCTION(u_strToUTF8),
	FUNCTION(u_errorName),
	FUNCTION(unorm2_getNFCInstance),
	FUNCTION(unorm2_getNFDInstance),
	FUNCTION(unorm2_getNFKCInstance),
	FUNCTION(unorm2_getNFKDInstance),
	FUNCTION(unorm2_getNFKCCasefoldInstance),
	FUNCTION(unorm2_normalize),
	FUNCTION(unorm2_isNormalized),
};

const void *sharp_icu(void)
{
	return &table;
}
