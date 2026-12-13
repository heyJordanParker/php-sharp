/* Spec section 34: see sharp_async.h. */
#include "php.h"
#include "zend_exceptions.h"
#include "zend_generators.h"
#include "ext/spl/spl_exceptions.h"

#include "sharp_async.h"

/* Whether `generator` has run nothing yet. A generator that has yielded, runs now, waits in a `yield from` or has ended
 * has run, so a second `await` of it is the program's mistake. */
static bool sharp_async_unstarted(zend_generator *generator)
{
	return generator->execute_data != NULL
		&& Z_TYPE(generator->value) == IS_UNDEF
		&& !(generator->flags & (ZEND_GENERATOR_CURRENTLY_RUNNING | ZEND_GENERATOR_AT_FIRST_YIELD))
		&& generator->node.parent == NULL
		&& generator->node.children == 0;
}

/* `Sharp\Internal\claim(\Generator $async): \Generator`: the Async an `await` runs, which runs once. An Async that has
 * started or ended is a program's second `await` of it, a `LogicException`. */
ZEND_FUNCTION(Sharp_Internal_claim)
{
	zval *async;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_OBJECT_OF_CLASS(async, zend_ce_generator)
	ZEND_PARSE_PARAMETERS_END();

	if (!sharp_async_unstarted((zend_generator *) Z_OBJ_P(async))) {
		zend_throw_exception(spl_ce_LogicException, "An Async runs once, and this one has run or is running.", 0);
		RETURN_THROWS();
	}

	RETURN_COPY(async);
}

static zend_function *sharp_generator_method(const char *lowercase_name, size_t length)
{
	zend_function *method = zend_hash_str_find_ptr(&zend_ce_generator->function_table, lowercase_name, length);
	ZEND_ASSERT(method != NULL && "Generator has the method");

	return method;
}

static void sharp_generator_call(zval *generator, const char *lowercase_name, size_t length, zval *argument, zval *result)
{
	zend_function *method = sharp_generator_method(lowercase_name, length);
	if (argument) {
		zend_call_known_instance_method_with_1_params(method, Z_OBJ_P(generator), result, argument);
	} else {
		zend_call_known_instance_method_with_0_params(method, Z_OBJ_P(generator), result);
	}
}

ZEND_API void sharp_async_drive(zval *async, zval *return_value)
{
	zval current, valid, next;

	ZVAL_UNDEF(&current);
	sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
	while (!EG(exception)) {
		ZVAL_UNDEF(&valid);
		sharp_generator_call(async, ZEND_STRL("valid"), NULL, &valid);
		bool running = !EG(exception) && zend_is_true(&valid);
		zval_ptr_dtor(&valid);
		if (!running) {
			break;
		}

		/* An I/O member yields its request, which no engine of this build serves yet. */
		zend_throw_exception(spl_ce_LogicException, "A generator yielded a request that nothing serves.", 0);
		break;
	}
	zval_ptr_dtor(&current);
	ZVAL_UNDEF(&next);
	if (EG(exception)) {
		ZVAL_NULL(return_value);
		return;
	}
	sharp_generator_call(async, ZEND_STRL("getreturn"), NULL, return_value);
}

/* `Sharp\Internal\drive(\Generator $async): mixed`: the program's driver. It runs the Async a handler's call gave, and
 * gives what the handler returns. */
ZEND_FUNCTION(Sharp_Internal_drive)
{
	zval *async;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_OBJECT_OF_CLASS(async, zend_ce_generator)
	ZEND_PARSE_PARAMETERS_END();

	sharp_async_drive(async, return_value);
}
