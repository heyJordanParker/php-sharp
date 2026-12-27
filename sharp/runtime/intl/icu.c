/* The functions of ICU that sharp/runtime calls, for a program that names one of PHP's functions that ICU answers. It
 * is an archive of its own, so no other program links ICU. The runtime's struct src/icu.rs `Icu` reads this table. */
#include <stddef.h>
#include <unicode/ubrk.h>
#include <unicode/ucol.h>
#include <unicode/uidna.h>
#include <unicode/uloc.h>
#include <unicode/unorm2.h>
#include <unicode/usearch.h>
#include <unicode/ustring.h>
#include <unicode/utext.h>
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
	void (*open_breaks)(void);
	void (*set_utext)(void);
	void (*next_break)(void);
	void (*close_breaks)(void);
	void (*open_utext)(void);
	void (*close_utext)(void);
	void (*open_search)(void);
	void (*search_collator)(void);
	void (*reset_search)(void);
	void (*set_offset)(void);
	void (*search_next)(void);
	void (*search_last)(void);
	void (*close_search)(void);
	void (*open_collator)(void);
	void (*set_attribute)(void);
	void (*collate)(void);
	void (*close_collator)(void);
	void (*open_idna)(void);
	void (*to_ascii)(void);
	void (*to_unicode)(void);
	void (*close_idna)(void);
	void (*canonicalize)(void);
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
	FUNCTION(ubrk_open),
	FUNCTION(ubrk_setUText),
	FUNCTION(ubrk_next),
	FUNCTION(ubrk_close),
	FUNCTION(utext_openUTF8),
	FUNCTION(utext_close),
	FUNCTION(usearch_open),
	FUNCTION(usearch_getCollator),
	FUNCTION(usearch_reset),
	FUNCTION(usearch_setOffset),
	FUNCTION(usearch_next),
	FUNCTION(usearch_last),
	FUNCTION(usearch_close),
	FUNCTION(ucol_open),
	FUNCTION(ucol_setAttribute),
	FUNCTION(ucol_strcoll),
	FUNCTION(ucol_close),
	FUNCTION(uidna_openUTS46),
	FUNCTION(uidna_nameToASCII_UTF8),
	FUNCTION(uidna_nameToUnicodeUTF8),
	FUNCTION(uidna_close),
	FUNCTION(uloc_canonicalize),
};

const void *sharp_icu(void)
{
	return &table;
}
