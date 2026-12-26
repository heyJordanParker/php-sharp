/* What ext/hash takes from the engine's headers, over engine.h. An options array holds its `seed` and `secret`. */

#include <limits.h>

typedef long zend_long;
typedef enum { SUCCESS = 0, FAILURE = -1 } zend_result;
typedef struct { char unused; } zend_object;
typedef struct { char unused; } zend_class_entry;
typedef struct { char unused; } zend_module_entry;
typedef struct { size_t len; const char *val; } zend_string;
typedef struct { int type; zend_long lval; zend_string *str; } zval;
typedef struct { zval *seed; zval *secret; } HashTable;

#define IS_LONG 4
#define IS_STRING 6
#define E_DEPRECATED 8192
#define EXPECTED(condition) (condition)
#define UNEXPECTED(condition) (condition)
#define ZEND_ATTRIBUTE_UNUSED __attribute__((unused))
#define ZEND_ASSERT(condition) ((void) 0)
#define zend_always_inline inline __attribute__((always_inline))
#define ecalloc calloc
#define emalloc malloc
#define efree free
#define Z_TYPE_P(value) ((value)->type)
#define Z_LVAL_P(value) ((value)->lval)
#define ZSTR_LEN(text) ((text)->len)
#define ZSTR_VAL(text) ((text)->val)
#define zval_try_get_string(value) ((value)->str)
#define zend_string_release(text) ((void) (text))
#define zend_hash_str_find_deref(table, name, length) ((length) == 4 ? (table)->seed : (table)->secret)
#define php_error_docref(docref, type, ...) ((void) 0)

extern __thread char sharp_hash_thrown[256];
#define zend_throw_error(class, ...) ((void) snprintf(sharp_hash_thrown, sizeof(sharp_hash_thrown), __VA_ARGS__))
