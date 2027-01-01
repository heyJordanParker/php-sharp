/* ext/mbstring/php_unicode.c with what its `mbstring.h` would give it, without the engine. */
#define _MBSTRING_H
#define MBSTRING_API
#include "zend.h"
#include "libmbfl/mbfl/mbfilter.h"

#include "php_unicode.c"

static unsigned char *sharp_mb_put(unsigned char *out, unsigned w)
{
	if (w < 0x80) {
		*out++ = w;
	} else if (w < 0x800) {
		*out++ = 0xC0 | (w >> 6);
		*out++ = 0x80 | (w & 0x3F);
	} else if (w < 0x10000) {
		*out++ = 0xE0 | (w >> 12);
		*out++ = 0x80 | ((w >> 6) & 0x3F);
		*out++ = 0x80 | (w & 0x3F);
	} else {
		*out++ = 0xF0 | (w >> 18);
		*out++ = 0x80 | ((w >> 12) & 0x3F);
		*out++ = 0x80 | ((w >> 6) & 0x3F);
		*out++ = 0x80 | (w & 0x3F);
	}
	return out;
}

/* `w` as `php_unicode_convert_case` maps it, where `lowered` says a title mode is within a word. */
static unsigned char *sharp_mb_map(int mode, bool lowered, unsigned w, unsigned char *out)
{
	const mbfl_encoding *utf8 = &mbfl_encoding_utf8;
	unsigned mapped;
	switch (mode) {
		case PHP_UNICODE_CASE_UPPER_SIMPLE: return sharp_mb_put(out, php_unicode_toupper_simple(w, utf8));
		case PHP_UNICODE_CASE_LOWER_SIMPLE: return sharp_mb_put(out, php_unicode_tolower_simple(w, utf8));
		case PHP_UNICODE_CASE_FOLD_SIMPLE: return sharp_mb_put(out, php_unicode_tofold_simple(w, utf8));
		case PHP_UNICODE_CASE_TITLE_SIMPLE:
			return sharp_mb_put(out, lowered ? php_unicode_tolower_simple(w, utf8) : php_unicode_totitle_simple(w, utf8));
		case PHP_UNICODE_CASE_UPPER: mapped = php_unicode_toupper_raw(w, utf8); break;
		case PHP_UNICODE_CASE_LOWER: mapped = php_unicode_tolower_raw(w, utf8); break;
		case PHP_UNICODE_CASE_FOLD: mapped = php_unicode_tofold_raw(w, utf8); break;
		default: mapped = lowered ? php_unicode_tolower_raw(w, utf8) : php_unicode_totitle_raw(w, utf8); break;
	}
	if (UNEXPECTED(mapped > 0xFFFFFF)) {
		uint32_t special[3];
		uint32_t *end = emit_special_casing_sequence(mapped, special);
		for (uint32_t *each = special; each < end; each++) {
			out = sharp_mb_put(out, *each);
		}
		return out;
	}
	return sharp_mb_put(out, mapped);
}

/* `php_unicode_convert_case` from valid UTF-8 to UTF-8, with no conversion buffers. It writes at most 3 * `length`
 * bytes at `out` and answers how many, or SIZE_MAX for a capital sigma whose lowercase the characters around it
 * decide. */
size_t sharp_mb_case_utf8(int mode, const unsigned char *in, size_t length, unsigned char *out)
{
	const unsigned char *end = in + length;
	unsigned char *start = out;
	bool titles = mode == PHP_UNICODE_CASE_TITLE || mode == PHP_UNICODE_CASE_TITLE_SIMPLE;
	bool lowered = false;
	while (in < end) {
		unsigned w = *in++;
		if (w < 0x80) {
			bool letter = (w | 0x20) - 'a' < 26;
			bool up = mode == PHP_UNICODE_CASE_UPPER || mode == PHP_UNICODE_CASE_UPPER_SIMPLE || (titles && !lowered);
			*out++ = letter ? (up ? w & ~0x20 : w | 0x20) : w;
			/* Unicode's case-ignorable ASCII characters. */
			if (titles && w != '\'' && w != '.' && w != ':' && w != '^' && w != '`') {
				lowered = letter;
			}
			continue;
		}
		if (w < 0xE0) {
			w = (w & 0x1F) << 6 | (in[0] & 0x3F);
			in += 1;
		} else if (w < 0xF0) {
			w = (w & 0x0F) << 12 | (in[0] & 0x3F) << 6 | (in[1] & 0x3F);
			in += 2;
		} else {
			w = (w & 0x07) << 18 | (in[0] & 0x3F) << 12 | (in[1] & 0x3F) << 6 | (in[2] & 0x3F);
			in += 3;
		}
		if (UNEXPECTED(w == 0x3A3) && (mode == PHP_UNICODE_CASE_LOWER || (mode == PHP_UNICODE_CASE_TITLE && lowered))) {
			return SIZE_MAX;
		}
		out = sharp_mb_map(mode, lowered, w, out);
		if (titles && !php_unicode_is_case_ignorable(w)) {
			lowered = php_unicode_is_cased(w);
		}
	}
	return out - start;
}

/* Both of the above for one mode, which take no tables of the others along. */
#define SHARP_MB_CASE(name, mode) \
	__attribute__((flatten)) zend_string *sharp_mb_##name(int given, const char *in, size_t length, \
		const mbfl_encoding *from, const mbfl_encoding *to, int illegal_mode, uint32_t substitute) \
	{ \
		(void)given; \
		return php_unicode_convert_case(mode, in, length, from, to, illegal_mode, substitute); \
	} \
	__attribute__((flatten)) size_t sharp_mb_##name##_utf8( \
		int given, const unsigned char *in, size_t length, unsigned char *out) \
	{ \
		(void)given; \
		return sharp_mb_case_utf8(mode, in, length, out); \
	}

SHARP_MB_CASE(upper, PHP_UNICODE_CASE_UPPER)
SHARP_MB_CASE(lower, PHP_UNICODE_CASE_LOWER)
