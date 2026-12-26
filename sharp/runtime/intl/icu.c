/* The functions of ICU that sharp/runtime calls, for a program that names one of PHP's functions that ICU answers. It
 * is an archive of its own, so no other program links ICU. The runtime's struct src/icu.rs `Icu` reads this table. */
#include <stddef.h>
#include <unicode/unorm2.h>
#include <unicode/ustring.h>
#include <unicode/utypes.h>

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
