/* The functions of ICU that sharp/runtime calls, for a program that names one of PHP's functions that ICU answers. It
 * is an archive of its own, so no other program links ICU. The runtime's struct src/icu.rs `Icu` reads this table. */
#include <stddef.h>
#include <unicode/ubrk.h>
#include <unicode/ucal.h>
#include <unicode/ucol.h>
#include <unicode/udat.h>
#include <unicode/uenum.h>
#include <unicode/uidna.h>
#include <unicode/uloc.h>
#include <unicode/unorm2.h>
#include <unicode/usearch.h>
#include <unicode/ustring.h>
#include <unicode/utext.h>
#include <unicode/utypes.h>

/* intl/message.cc's, whose address alone the table takes. */
void sharp_icu_format(void);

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
	void (*open_calendar)(void);
	void (*close_calendar)(void);
	void (*clone_calendar)(void);
	void (*get_field)(void);
	void (*set_field)(void);
	void (*set_date_time)(void);
	void (*set_millis)(void);
	void (*get_millis)(void);
	void (*clear_calendar)(void);
	void (*clear_field)(void);
	void (*set_calendar_attribute)(void);
	void (*canonical_zone)(void);
	void (*iana_zone)(void);
	void (*offset_from_local)(void);
	void (*open_zones)(void);
	void (*next_name)(void);
	void (*close_names)(void);
	void (*open_format)(void);
	void (*close_format)(void);
	void (*apply_pattern)(void);
	void (*format_date)(void);
	void (*parse_calendar)(void);
	void (*format_calendar)(void);
	void (*set_format_calendar)(void);
	void (*canonicalize)(void);
	void (*format_message)(void);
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
	FUNCTION(ucal_open),
	FUNCTION(ucal_close),
	FUNCTION(ucal_clone),
	FUNCTION(ucal_get),
	FUNCTION(ucal_set),
	FUNCTION(ucal_setDateTime),
	FUNCTION(ucal_setMillis),
	FUNCTION(ucal_getMillis),
	FUNCTION(ucal_clear),
	FUNCTION(ucal_clearField),
	FUNCTION(ucal_setAttribute),
	FUNCTION(ucal_getCanonicalTimeZoneID),
	FUNCTION(ucal_getIanaTimeZoneID),
	FUNCTION(ucal_getTimeZoneOffsetFromLocal),
	FUNCTION(ucal_openTimeZones),
	FUNCTION(uenum_next),
	FUNCTION(uenum_close),
	FUNCTION(udat_open),
	FUNCTION(udat_close),
	FUNCTION(udat_applyPattern),
	FUNCTION(udat_format),
	FUNCTION(udat_parseCalendar),
	FUNCTION(udat_getCalendar),
	FUNCTION(udat_setCalendar),
	FUNCTION(uloc_canonicalize),
	FUNCTION(sharp_icu_format),
};

const void *sharp_icu(void)
{
	return &table;
}
