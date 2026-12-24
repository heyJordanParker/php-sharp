/* The part of the engine's headers that ext/mbstring's libmbfl and php_unicode.c use, on the C library alone. */
#ifndef SHARP_ZEND_H
#define SHARP_ZEND_H

#include <assert.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/types.h>

typedef struct {
	uint32_t refcount;
	uint32_t type_info;
	uint64_t h;
	size_t len;
	char val[];
} zend_string;

typedef uintptr_t zend_uintptr_t;
typedef uint64_t zend_ulong;

typedef enum { SUCCESS = 0, FAILURE = -1 } zend_result;

#define GC_STRING 0
#define IS_STR_VALID_UTF8 0
#define GC_SET_REFCOUNT(string, count) ((string)->refcount = (count))
#define GC_TYPE_INFO(string) ((string)->type_info)
#define GC_ADD_FLAGS(string, flags) ((string)->type_info |= (flags))
#define ZSTR_H(string) ((string)->h)
#define ZSTR_VAL(string) ((string)->val)
#define ZSTR_LEN(string) ((string)->len)
#define _ZSTR_STRUCT_SIZE(length) (offsetof(zend_string, val) + (length) + 1)

static inline zend_string *zend_string_alloc(size_t length, bool persistent)
{
	zend_string *string = malloc(_ZSTR_STRUCT_SIZE(length));

	(void)persistent;
	if (!string) {
		abort();
	}
	string->len = length;

	return string;
}

static inline zend_string *zend_string_init(const char *text, size_t length, bool persistent)
{
	zend_string *string = zend_string_alloc(length, persistent);

	memcpy(string->val, text, length);
	string->val[length] = '\0';

	return string;
}

#define zend_string_init_fast(text, length) zend_string_init(text, length, false)
#define zend_empty_string zend_string_init("", 0, false)
#define ZSTR_EMPTY_ALLOC() zend_empty_string
#define zend_string_free(string) free(string)
#define zend_string_efree(string) free(string)

static inline void *emalloc(size_t size)
{
	void *memory = malloc(size);

	if (!memory) {
		abort();
	}

	return memory;
}

#define efree(memory) free(memory)
#define ecalloc(count, size) calloc(count, size)
#define erealloc(memory, size) realloc(memory, size)
#define zend_safe_address_guarded(count, size, offset) ((count) * (size) + (offset))
#define EMPTY_SWITCH_DEFAULT_CASE() \
	default: \
		__builtin_unreachable();
#define safe_emalloc(count, size, offset) emalloc((count) * (size) + (offset))
#define safe_ferealloc(memory, count, size, offset, fallible) realloc(memory, (count) * (size) + (offset))

#define EXPECTED(condition) __builtin_expect(!!(condition), 1)
#define UNEXPECTED(condition) __builtin_expect(!!(condition), 0)
#define zend_always_inline inline __attribute__((always_inline))
#define ZEND_ASSERT(condition) ((void)0)
#define ZEND_UNREACHABLE() __builtin_unreachable()
#define ZEND_FALLTHROUGH __attribute__((fallthrough))
#define ZEND_NONSTRING
#define ZEND_NO_SANITIZE_ADDRESS
#define ZEND_ATTRIBUTE_UNUSED __attribute__((unused))
#define ZEND_EXTERN_MODULE_GLOBALS(name)
#define zend_ulong_ntz(value) __builtin_ctzll(value)

#ifndef MIN
#define MIN(one, two) ((one) < (two) ? (one) : (two))
#define MAX(one, two) ((one) > (two) ? (one) : (two))
#endif

#endif
