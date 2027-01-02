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

/* What the Latin-1, Greek or Cyrillic letter `w` of two bytes is in upper or in lower case, where that is a fixed step
 * away, and else 0. A title and a fold change these letters as upper and lower case do. */
static inline unsigned sharp_mb_near(bool up, unsigned w)
{
	if (w >= 0x400 && w < 0x460) {
		if (up) {
			return w < 0x430 ? w : w < 0x450 ? w - 0x20 : w - 0x50;
		}
		return w >= 0x430 ? w : w < 0x410 ? w + 0x50 : w + 0x20;
	}
	if (w >= 0xC0 && w < 0xFF && w != 0xD7 && w != 0xF7 && w != 0xDF) {
		return up ? w & ~0x20 : w | 0x20;
	}
	if (up ? w >= 0x3B1 && w < 0x3CA && w != 0x3C2 : w >= 0x391 && w < 0x3AA && w != 0x3A2 && w != 0x3A3) {
		return up ? w - 0x20 : w + 0x20;
	}
	return 0;
}

/* Whether one of eight bytes is an ASCII character that Unicode's Case_Ignorable has. */
static inline bool sharp_mb_ignores(uint64_t eight)
{
	const uint64_t each = 0x0101010101010101;
	uint64_t found = 0;
	for (const char *ignored = "'.:^`"; *ignored; ignored++) {
		uint64_t other = eight ^ each * (unsigned char) *ignored;
		found |= (other - each) & ~other & each * 0x80;
	}
	return found != 0;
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
	bool uppers = mode == PHP_UNICODE_CASE_UPPER || mode == PHP_UNICODE_CASE_UPPER_SIMPLE;
	while (in < end) {
		/* The ASCII bytes before the first other one of eight, at once. What is written past them is written again. */
		while (end - in >= 8) {
			const uint64_t each = 0x0101010101010101;
			const uint64_t high = each * 0x80;
			uint64_t eight;
			memcpy(&eight, in, 8);
			uint64_t others = eight & high;
			/* What is added gives a letter, and no byte below it, its high bit. */
			uint64_t small = (eight | each * 0x20) & ~high;
			uint64_t letters = (small + each * (0x80 - 'a')) & ~(small + each * (0x80 - 'a' - 26)) & high & ~others;
			uint64_t capitals = uppers ? letters : 0;
			unsigned ascii = others ? __builtin_ctzll(others) / 8 : 8;
			if (titles) {
				if (ascii == 0 || sharp_mb_ignores(eight)) {
					break;
				}
				capitals = letters & ~(letters << 8 | (lowered ? 0x80 : 0));
				lowered = letters >> (ascii * 8 - 1) & 1;
			}
			eight = (eight | letters >> 2) ^ capitals >> 2;
			memcpy(out, &eight, 8);
			in += ascii;
			out += ascii;
			if (others) {
				break;
			}
		}
		if (in == end) {
			break;
		}
		unsigned w = *in++;
		bool up = uppers || (titles && !lowered);
		if (w < 0x80) {
			bool letter = (w | 0x20) - 'a' < 26;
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
			unsigned near = sharp_mb_near(up, w);
			if (near) {
				*out++ = 0xC0 | (near >> 6);
				*out++ = 0x80 | (near & 0x3F);
				lowered = true;
				continue;
			}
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
