/* Spec section 34: see sharp_promise.h. */
#include "php.h"
#include "zend_closures.h"
#include "zend_exceptions.h"
#include "zend_fibers.h"

#include "sharp_promise.h"

static zend_function *sharp_fiber_method(const char *lowercase_name, size_t length)
{
	zend_function *method = zend_hash_str_find_ptr(&zend_ce_fiber->function_table, lowercase_name, length);
	ZEND_ASSERT(method != NULL && "Fiber has the method");

	return method;
}

/* Spec section 34: `Sharp\Internal\fiberStart(\Closure $body): object`, a new fiber that runs `$body`, started, so it
 * has run until its first suspend or its end. An exception `$body` throws leaves the call. */
ZEND_FUNCTION(Sharp_Internal_fiberStart)
{
	zval *body;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_OBJECT_OF_CLASS(body, zend_ce_closure)
	ZEND_PARSE_PARAMETERS_END();

	zval fiber, started;
	object_init_ex(&fiber, zend_ce_fiber);
	zend_call_known_instance_method_with_1_params(zend_ce_fiber->constructor, Z_OBJ(fiber), NULL, body);
	if (EG(exception)) {
		zval_ptr_dtor(&fiber);
		RETURN_THROWS();
	}

	ZVAL_UNDEF(&started);
	zend_call_known_instance_method_with_0_params(sharp_fiber_method("start", sizeof("start") - 1), Z_OBJ(fiber), &started);
	zval_ptr_dtor(&started);
	if (EG(exception)) {
		zval_ptr_dtor(&fiber);
		RETURN_THROWS();
	}

	RETURN_COPY_VALUE(&fiber);
}

/* Spec section 34: `Sharp\Internal\fiberSuspend(): void`, parks the running fiber until `fiberResume` resumes it. */
ZEND_FUNCTION(Sharp_Internal_fiberSuspend)
{
	ZEND_PARSE_PARAMETERS_NONE();

	zval suspended;
	ZVAL_UNDEF(&suspended);
	zend_call_known_function(sharp_fiber_method("suspend", sizeof("suspend") - 1), NULL, zend_ce_fiber, &suspended, 0, NULL, NULL);
	zval_ptr_dtor(&suspended);
}

/* Spec section 34: `Sharp\Internal\fiberCurrent(): ?object`, the running fiber, or null outside one. */
ZEND_FUNCTION(Sharp_Internal_fiberCurrent)
{
	ZEND_PARSE_PARAMETERS_NONE();

	zend_function *current = sharp_fiber_method("getcurrent", sizeof("getcurrent") - 1);
	zend_call_known_function(current, NULL, zend_ce_fiber, return_value, 0, NULL, NULL);
}

/* Spec section 34: `Sharp\Internal\fiberResume(object $fiber): void`, resumes a fiber `fiberSuspend` parked. */
ZEND_FUNCTION(Sharp_Internal_fiberResume)
{
	zval *fiber;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_OBJECT_OF_CLASS(fiber, zend_ce_fiber)
	ZEND_PARSE_PARAMETERS_END();

	zval resumed;
	ZVAL_UNDEF(&resumed);
	zend_call_known_instance_method_with_0_params(sharp_fiber_method("resume", sizeof("resume") - 1), Z_OBJ_P(fiber), &resumed);
	zval_ptr_dtor(&resumed);
}
