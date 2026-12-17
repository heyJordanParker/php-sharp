/* Spec section 23: the engine throws PHP#'s exception types of the namespace `Sharp`, each of which extends the host
 * class it takes the place of, so plain PHP that catches that class catches it. Before the standard library loads, each
 * throws the host class. */
#ifndef SHARP_EXCEPTIONS_H
#define SHARP_EXCEPTIONS_H

#include "php.h"

/* A call the object's state doesn't allow: `Sharp\InvalidOperationException`, a `\LogicException` before the library
 * loads. */
ZEND_COLD void sharp_throw_invalid_operation(const char *format, ...) ZEND_ATTRIBUTE_FORMAT(printf, 1, 2);

/* An argument that breaks the callee's precondition, the parameter `parameter` names, or none for NULL:
 * `Sharp\ArgumentException`, a `\ValueError` before the library loads. */
ZEND_COLD void sharp_throw_argument(const char *parameter, const char *format, ...) ZEND_ATTRIBUTE_FORMAT(printf, 2, 3);

/* An argument outside the range of the parameter `parameter`: `Sharp\ArgumentOutOfRangeException`. */
ZEND_COLD void sharp_throw_argument_out_of_range(const char *parameter, const char *format, ...)
	ZEND_ATTRIBUTE_FORMAT(printf, 2, 3);

/* The argument number `argument` of the running function breaks its precondition, as `zend_argument_value_error` words
 * it: `Sharp\ArgumentException`. */
ZEND_COLD void sharp_throw_argument_value(uint32_t argument, const char *format, ...) ZEND_ATTRIBUTE_FORMAT(printf, 2, 3);

/* Text that doesn't hold the format it must: `Sharp\FormatException`, a `\JsonException` before the library loads. */
ZEND_COLD void sharp_throw_format(zend_long code, const char *format, ...) ZEND_ATTRIBUTE_FORMAT(printf, 2, 3);

/* A read or a write that failed outside the program: `Sharp\IOException`, a `\RuntimeException` before the library
 * loads. */
ZEND_COLD void sharp_throw_io(const char *format, ...) ZEND_ATTRIBUTE_FORMAT(printf, 1, 2);

/* Throws `Sharp\<name>`, `length` bytes long, whose constructor takes the message alone, or `host` before the library
 * loads. */
ZEND_COLD void sharp_throw_exception(const char *name, size_t length, zend_class_entry *host, const char *format, ...)
	ZEND_ATTRIBUTE_FORMAT(printf, 4, 5);

/* The class `Sharp\<name>`, `length` bytes long, or `host` when the standard library has not declared it. */
zend_class_entry *sharp_exception_class(const char *name, size_t length, zend_class_entry *host);

#endif
