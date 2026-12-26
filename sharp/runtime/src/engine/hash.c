/* What an algorithm's table names of ext/hash/hash.c. No native program serializes a context. */

#include "php_hash.h"

__thread char sharp_hash_thrown[256];

void sharp_hash_clear(void)
{
	sharp_hash_thrown[0] = 0;
}

const char *sharp_hash_message(void)
{
	return sharp_hash_thrown;
}

PHP_HASH_API zend_result php_hash_copy(const void *ops, const void *orig_context, void *dest_context)
{
	memcpy(dest_context, orig_context, ((const php_hash_ops *) ops)->context_size);

	return SUCCESS;
}

PHP_HASH_API hash_spec_result php_hash_serialize(const php_hashcontext_object *context, zend_long *magic, zval *zv)
{
	return HASH_SPEC_FAILURE;
}

PHP_HASH_API hash_spec_result php_hash_serialize_spec(const php_hashcontext_object *context, zval *zv, const char *spec)
{
	return HASH_SPEC_FAILURE;
}

PHP_HASH_API hash_spec_result php_hash_unserialize(php_hashcontext_object *context, zend_long magic, const zval *zv)
{
	return HASH_SPEC_FAILURE;
}

PHP_HASH_API hash_spec_result php_hash_unserialize_spec(php_hashcontext_object *hash, const zval *zv, const char *spec)
{
	return HASH_SPEC_FAILURE;
}
