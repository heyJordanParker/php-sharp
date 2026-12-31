/* What `mbstring` needs of libmbfl's inline functions and tables. */
#include "zend.h"
#include "libmbfl/mbfl/mbfilter.h"
#include "libmbfl/mbfl/eaw_table.h"
#include "libmbfl/filters/mbfilter_cjk.h"
#include "rare_cp_bitvec.h"

/* Which family an encoding is in: UTF-8 and its carriers' variants, UTF-8 itself, MacJapanese, and those `mb_ord` and
 * `mb_chr` refuse. Its number says it, since the encoding itself holds the tables of its characters. */
int sharp_mb_kind(const mbfl_encoding *encoding)
{
	enum mbfl_no_encoding number = encoding->no_encoding;
	int kind = 0;

	if (number >= mbfl_no_encoding_utf8 && number <= mbfl_no_encoding_utf8_sb) {
		kind |= 1;
	}
	if (number == mbfl_no_encoding_utf8) {
		kind |= 2;
	}
	if (number == mbfl_no_encoding_sjis_mac) {
		kind |= 4;
	}
	if ((number >= mbfl_no_encoding_invalid && number <= mbfl_no_encoding_qprint)
		|| (number >= mbfl_no_encoding_utf7 && number <= mbfl_no_encoding_utf7imap)
		|| (number >= mbfl_no_encoding_jis && number <= mbfl_no_encoding_2022jpms)
		|| (number >= mbfl_no_encoding_cp50220 && number <= mbfl_no_encoding_cp50222)) {
		kind |= 8;
	}

	return kind;
}

mb_convert_buf *sharp_mb_buf_new(size_t size, uint32_t substitute, unsigned mode)
{
	mb_convert_buf *buffer = emalloc(sizeof(mb_convert_buf));

	mb_convert_buf_init(buffer, size, substitute, mode);

	return buffer;
}

/* Appends bytes as they are, after what was converted. */
void sharp_mb_buf_append(mb_convert_buf *buffer, const unsigned char *bytes, size_t length)
{
	if (mb_convert_buf_ensure(buffer, &buffer->out, &buffer->limit, length) == SUCCESS) {
		memcpy(buffer->out, bytes, length);
		buffer->out += length;
	}
}

zend_string *sharp_mb_buf_finish(mb_convert_buf *buffer)
{
	zend_string *result = mb_convert_buf_result_raw(buffer);

	efree(buffer);

	return result;
}

/* What an encoding writes at the end of no text at all, which `mb_fast_convert` leaves out. */
zend_string *sharp_mb_ended(const mbfl_encoding *to)
{
	mb_convert_buf buffer;

	mb_convert_buf_init(&buffer, 0, '?', MBFL_OUTPUTFILTER_ILLEGAL_MODE_CHAR);
	to->from_wchar(NULL, 0, &buffer, true);

	return mb_convert_buf_result(&buffer, to);
}

const unsigned char *sharp_mb_buf_bytes(const mb_convert_buf *buffer, size_t *length)
{
	*length = buffer->out - (unsigned char *)ZSTR_VAL(buffer->str);

	return (unsigned char *)ZSTR_VAL(buffer->str);
}

unsigned sharp_mb_buf_state(const mb_convert_buf *buffer)
{
	return buffer->state;
}

/* Takes back what was written past a length, and the state the encoder was in there. */
void sharp_mb_buf_rewind(mb_convert_buf *buffer, size_t length, unsigned state)
{
	buffer->out = (unsigned char *)ZSTR_VAL(buffer->str) + length;
	buffer->state = state;
}

static size_t width_of(uint32_t code)
{
	unsigned int low = 0, high = sizeof(mbfl_eaw_table) / sizeof(mbfl_eaw_table[0]);

	if (code < FIRST_DOUBLEWIDTH_CODEPOINT) {
		return 1;
	}
	while (low < high) {
		unsigned int probe = (low + high) / 2;

		if (code < mbfl_eaw_table[probe].begin) {
			high = probe;
		} else if (code > mbfl_eaw_table[probe].end) {
			low = probe + 1;
		} else {
			return 2;
		}
	}

	return 1;
}

/* How many columns of a terminal the code points take. */
size_t sharp_mb_width(const uint32_t *codes, size_t count)
{
	size_t width = 0;

	for (size_t at = 0; at < count; at++) {
		width += width_of(codes[at]);
	}

	return width;
}

/* Adds `estimate_demerits` of each code point, and says no where `strict` meets bytes the encoding cannot hold. */
bool sharp_mb_demerits(const uint32_t *codes, size_t count, bool strict, uint64_t *demerits)
{
	for (size_t at = 0; at < count; at++) {
		uint32_t code = codes[at];

		if (code == MBFL_BAD_INPUT) {
			if (strict) {
				return false;
			}
			*demerits += 1000;
		} else if (code > 0xFFFF) {
			*demerits += 40;
		} else if (code >= 0x21 && code <= 0x2F) {
			*demerits += 6;
		} else if ((rare_codepoint_bitvec[code >> 5] >> (code & 0x1F)) & 1) {
			*demerits += 30;
		} else {
			*demerits += 1;
		}
	}

	return true;
}
