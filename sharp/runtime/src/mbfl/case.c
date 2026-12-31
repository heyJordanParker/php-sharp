/* ext/mbstring/php_unicode.c with what its `mbstring.h` would give it, without the engine. */
#define _MBSTRING_H
#define MBSTRING_API
#include "zend.h"
#include "libmbfl/mbfl/mbfilter.h"

#include "php_unicode.c"

/* Unicode's `Cased` and `Case_Ignorable`, which the build takes out of the table of every property. */
#include "sharp_cased.h"

static bool sharp_mb_in(const unsigned ranges[][2], size_t count, unsigned w)
{
	size_t from = 0;
	while (from < count) {
		size_t middle = from + (count - from) / 2;
		if (w > ranges[middle][1]) {
			from = middle + 1;
		} else if (w < ranges[middle][0]) {
			count = middle;
		} else {
			return true;
		}
	}
	return false;
}

static bool sharp_mb_cased(unsigned w)
{
	return sharp_mb_in(sharp_cased, sizeof(sharp_cased) / sizeof(*sharp_cased), w);
}

static bool sharp_mb_ignorable(unsigned w)
{
	return sharp_mb_in(sharp_case_ignorable, sizeof(sharp_case_ignorable) / sizeof(*sharp_case_ignorable), w);
}

/* The character at `*at` of valid UTF-8, which it moves past. */
static unsigned sharp_mb_take(const unsigned char **at)
{
	const unsigned char *in = *at;
	unsigned w = *in++;
	if (w < 0x80) {
	} else if (w < 0xE0) {
		w = (w & 0x1F) << 6 | (in[0] & 0x3F);
		in += 1;
	} else if (w < 0xF0) {
		w = (w & 0x0F) << 12 | (in[0] & 0x3F) << 6 | (in[1] & 0x3F);
		in += 2;
	} else {
		w = (w & 0x07) << 18 | (in[0] & 0x3F) << 12 | (in[1] & 0x3F) << 6 | (in[2] & 0x3F);
		in += 3;
	}
	*at = in;
	return w;
}

/* Whether the capital sigma before `past` ends a word: a cased letter stands before it and none after it, past any
 * characters a word's case ignores. */
static bool sharp_mb_ends_word(const unsigned char *start, const unsigned char *past, const unsigned char *end)
{
	const unsigned char *at = past - 2;
	unsigned w = 0;
	do {
		if (at == start) {
			return false;
		}
		do {
			at--;
		} while ((*at & 0xC0) == 0x80);
		const unsigned char *from = at;
		w = sharp_mb_take(&from);
	} while (sharp_mb_ignorable(w));
	if (!sharp_mb_cased(w)) {
		return false;
	}
	while (past < end) {
		w = sharp_mb_take(&past);
		if (!sharp_mb_ignorable(w)) {
			return !sharp_mb_cased(w);
		}
	}
	return true;
}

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
static inline __attribute__((always_inline)) unsigned char *sharp_mb_map(int mode, bool lowered, unsigned w, unsigned char *out)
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
 * bytes at `out` and answers how many. Each `broken`, unless it is 0, stands for a broken character: it becomes a `?`,
 * and leaves a title within the word it is in. */
static inline __attribute__((always_inline)) size_t sharp_mb_change(
	int mode, const unsigned char *in, size_t length, unsigned char *out, unsigned broken)
{
	const unsigned char *first = in, *end = in + length;
	unsigned char *start = out;
	bool titles = mode == PHP_UNICODE_CASE_TITLE || mode == PHP_UNICODE_CASE_TITLE_SIMPLE;
	bool lowered = false;
	while (in < end) {
		unsigned w = *in;
		if (w < 0x80) {
			bool letter = (w | 0x20) - 'a' < 26;
			bool up = mode == PHP_UNICODE_CASE_UPPER || mode == PHP_UNICODE_CASE_UPPER_SIMPLE || (titles && !lowered);
			in++;
			*out++ = letter ? (up ? w & ~0x20 : w | 0x20) : w;
			/* Unicode's case-ignorable ASCII characters. */
			if (titles && w != '\'' && w != '.' && w != ':' && w != '^' && w != '`') {
				lowered = letter;
			}
			continue;
		}
		w = sharp_mb_take(&in);
		if (titles && UNEXPECTED(w == broken)) {
			*out++ = '?';
			continue;
		}
		if (UNEXPECTED(w == 0x3A3) && (mode == PHP_UNICODE_CASE_LOWER || (mode == PHP_UNICODE_CASE_TITLE && lowered))
			&& sharp_mb_ends_word(first, in, end)) {
			out = sharp_mb_put(out, 0x3C2);
		} else {
			out = sharp_mb_map(mode, lowered, w, out);
		}
		if (titles && !sharp_mb_ignorable(w)) {
			lowered = sharp_mb_cased(w);
		}
	}
	return out - start;
}

size_t sharp_mb_case_utf8(int mode, const unsigned char *in, size_t length, unsigned char *out, unsigned broken)
{
	return sharp_mb_change(mode, in, length, out, broken);
}

/* The two modes most programs ask for alone, which name no table of the others. */
size_t sharp_mb_upper_utf8(int mode, const unsigned char *in, size_t length, unsigned char *out, unsigned broken)
{
	return sharp_mb_change(PHP_UNICODE_CASE_UPPER, in, length, out, 0);
}

size_t sharp_mb_lower_utf8(int mode, const unsigned char *in, size_t length, unsigned char *out, unsigned broken)
{
	return sharp_mb_change(PHP_UNICODE_CASE_LOWER, in, length, out, 0);
}
