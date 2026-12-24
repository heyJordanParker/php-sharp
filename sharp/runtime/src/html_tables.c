#include <stddef.h>
#include <stdint.h>

#include "html_tables.h"

/* ENT_HTML_DOC_TYPE_MASK and its document types. */
#define DOCUMENT(flags) ((flags) & (16 | 32))
#define HTML401 0
#define HTML5 (16 | 32)
#define XHTML 32

/* The bucket of the inverse map a named entity of this hash is in, which html.c's unescape_inverse_map picks. */
const entity_cp_map *sharp_html_bucket(int all, int flags, unsigned long hash)
{
	const entity_ht *table;
	int document = DOCUMENT(flags);

	if (all) {
		table = document == HTML401 || document == XHTML ? &ent_ht_html4
			: document == HTML5 ? &ent_ht_html5 : &ent_ht_be_apos;
	} else {
		table = document == HTML401 ? &ent_ht_be_noapos : &ent_ht_be_apos;
	}

	return table->buckets[hash % table->num_elems];
}

/* The basic entity of a code point below 64, or NULL. */
const char *sharp_html_basic(int flags, unsigned code, size_t *length)
{
	const entity_stage3_row *table = DOCUMENT(flags) == HTML401 ? stage3_table_be_noapos_00000 : stage3_table_be_apos_00000;

	*length = table[code].data.ent.entity_len;

	return table[code].data.ent.entity;
}

/* The row of every named entity a code point starts, or NULL past the last one. */
static const entity_stage3_row *row(int flags, unsigned code)
{
	const entity_stage1_row *table = DOCUMENT(flags) == HTML5 ? entity_ms_table_html5 : entity_ms_table_html4;

	if (ENT_STAGE1_INDEX(code) > 0x1D) {
		return NULL;
	}

	return &table[ENT_STAGE1_INDEX(code)][ENT_STAGE2_INDEX(code)][ENT_STAGE3_INDEX(code)];
}

/* A code point's named entity, or NULL. `pairs` says whether another code point may join it into one entity. */
const char *sharp_html_entity(int flags, unsigned code, size_t *length, int *pairs)
{
	const entity_stage3_row *found = row(flags, code);

	*pairs = 0;
	*length = 0;
	if (!found) {
		return NULL;
	}
	if (found->ambiguous) {
		*pairs = 1;
		*length = found->data.multicodepoint_table[0].leading_entry.default_entity_len;

		return found->data.multicodepoint_table[0].leading_entry.default_entity;
	}
	*length = found->data.ent.entity_len;

	return found->data.ent.entity;
}

/* The one entity two code points make, or NULL. */
const char *sharp_html_pair(int flags, unsigned code, unsigned second, size_t *length)
{
	const entity_multicodepoint_row *rows = row(flags, code)->data.multicodepoint_table;
	unsigned at;

	for (at = 1; at <= rows[0].leading_entry.size; at++) {
		if (rows[at].normal_entry.second_cp == second) {
			*length = rows[at].normal_entry.entity_len;

			return rows[at].normal_entry.entity;
		}
	}

	return NULL;
}

/* The code point a single-byte charset's byte is, and 0xFFFF for none. */
unsigned sharp_html_to_unicode(int charset, unsigned code)
{
	return enc_to_uni_index[charset]->inner[(code & 0xC0) >> 6]->uni_cp[code & 0x3F];
}

/* The table of a charset's bytes past the identity ones, by code point. */
const uni_to_enc *sharp_html_from_unicode(int charset, size_t *count)
{
#define TABLE(name) \
	*count = sizeof(name) / sizeof(*name); \
	return name

	switch (charset) {
	case cs_8859_15:
		TABLE(unimap_iso885915);
	case cs_cp1252:
		TABLE(unimap_win1252);
	case cs_cp1251:
		TABLE(unimap_win1251);
	case cs_koi8r:
		TABLE(unimap_koi8r);
	case cs_cp866:
		TABLE(unimap_cp866);
	default:
		TABLE(unimap_macroman);
	}
}
