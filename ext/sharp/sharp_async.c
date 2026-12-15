/* Spec section 34: see sharp_async.h. */
#include "php.h"
#include "zend_exceptions.h"
#include "zend_generators.h"
#include "ext/spl/spl_exceptions.h"
#include <errno.h>
#include <poll.h>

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

/* The worker thread's flag that its request's time limit passed and the generators it runs are unwinding. php-http's
 * heartbeat reads it and fires the worker no more, so the cleanup of a stopped call, which may await, runs to its end. */
ZEND_TLS zend_atomic_bool sharp_async_unwinding;

ZEND_API zend_atomic_bool *sharp_async_unwinding_flag(void)
{
	return &sharp_async_unwinding;
}

/* The start, the answer and the stop of the HTTP exchange of ext/sharp's Rust client, whose bytes each cross as one
 * string, src/http.rs. */
typedef struct { const char *ptr; size_t len; } sharp_http_str;
extern void *sharp_http_start(sharp_http_str payload, int *read_end);
extern sharp_http_str sharp_http_finish(void *exchange, bool *ok);
extern void sharp_http_cancel(void *exchange);
extern void sharp_native_str_free(sharp_http_str string);

/* Waits until the exchange wrote its answer, true, or until the request's time limit fired while the worker was not
 * unwinding, false. A signal the server's heartbeat sends makes the wait return at once, and the wait returns each 50
 * milliseconds besides, since the timer of PHP's own limit raises no signal on every platform. */
static bool sharp_async_wait(int read_end, bool unwinding)
{
	struct pollfd watched = { .fd = read_end, .events = POLLIN, .revents = 0 };

	for (;;) {
		int ready = poll(&watched, 1, 50);
		if (ready > 0 || (ready < 0 && errno != EINTR)) {
			return true;
		}
		if (!unwinding && zend_atomic_bool_load_ex(&EG(timed_out))) {
			return false;
		}
	}
}

/* Throws a RuntimeException of `message` into the generator, which resumes with it. */
static void sharp_async_throw_into(zval *async, zend_string *message, zval *next)
{
	zend_throw_exception(spl_ce_RuntimeException, ZSTR_VAL(message), 0);
	zend_object *failure = EG(exception);
	GC_ADDREF(failure);
	zend_clear_exception();
	zval thrown;
	ZVAL_OBJ(&thrown, failure);
	sharp_generator_call(async, ZEND_STRL("throw"), &thrown, next);
	zval_ptr_dtor(&thrown);
}

ZEND_API void sharp_async_drive(zval *async, zval *return_value)
{
	zend_generator *generator = (zend_generator *) Z_OBJ_P(async);
	bool unwinding = false;
	zval current, valid, next;

	ZVAL_UNDEF(&current);
	sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
	for (;;) {
		if (EG(exception)) {
			break;
		}
		ZVAL_UNDEF(&valid);
		sharp_generator_call(async, ZEND_STRL("valid"), NULL, &valid);
		bool running = !EG(exception) && zend_is_true(&valid);
		zval_ptr_dtor(&valid);
		if (!running) {
			break;
		}
		if (Z_TYPE(current) != IS_STRING) {
			zend_throw_exception(spl_ce_LogicException, "A generator yielded a value no driver serves.", 0);
			break;
		}

		int read_end = -1;
		sharp_http_str payload = { Z_STRVAL(current), Z_STRLEN(current) };
		void *exchange = sharp_http_start(payload, &read_end);
		bool answered = exchange != NULL && sharp_async_wait(read_end, unwinding);
		ZVAL_UNDEF(&next);
		if (!answered) {
			if (exchange != NULL) {
				sharp_http_cancel(exchange);
			}
			zend_atomic_bool_store(&sharp_async_unwinding, true);
			zend_atomic_bool_store(&EG(timed_out), false);
			zend_atomic_bool_store(&EG(vm_interrupt), false);
			unwinding = true;
			zval stop;
			ZVAL_OBJ(&stop, zend_create_graceful_exit());
			if (zend_generator_throw_exception(zend_generator_get_current(generator), &stop) == SUCCESS) {
				zend_generator_resume(generator);
			}
		} else {
			bool ok = false;
			sharp_http_str answer = sharp_http_finish(exchange, &ok);
			zend_string *text = zend_string_init(answer.ptr, answer.len, false);
			sharp_native_str_free(answer);
			if (ok) {
				zval sent;
				ZVAL_STR(&sent, text);
				sharp_generator_call(async, ZEND_STRL("send"), &sent, &next);
				zval_ptr_dtor(&sent);
			} else {
				sharp_async_throw_into(async, text, &next);
				zend_string_release(text);
			}
		}
		zval_ptr_dtor(&next);
		zval_ptr_dtor(&current);
		ZVAL_UNDEF(&current);
		if (!EG(exception)) {
			sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
		}
	}
	zval_ptr_dtor(&current);
	if (unwinding) {
		if (EG(exception)) {
			zend_clear_exception();
		}
		zend_atomic_bool_store(&sharp_async_unwinding, false);
		zend_timeout();
	}
	if (EG(exception)) {
		ZVAL_NULL(return_value);
		return;
	}
	sharp_generator_call(async, ZEND_STRL("getreturn"), NULL, return_value);
}

/* `Sharp\Internal\request(string $request): string`: a call a synchronous library member makes on the I/O thread,
 * as the Redis stores make each command. The request's thread sleeps until the I/O thread answers, as it does while a
 * driver serves an `await`, and the answer is returned, or thrown as a RuntimeException of its message. */
ZEND_FUNCTION(Sharp_Internal_request)
{
	zend_string *request;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(request)
	ZEND_PARSE_PARAMETERS_END();

	int read_end = -1;
	sharp_http_str payload = { ZSTR_VAL(request), ZSTR_LEN(request) };
	void *exchange = sharp_http_start(payload, &read_end);
	if (exchange == NULL) {
		zend_throw_exception(spl_ce_RuntimeException, "The I/O thread could not take the request.", 0);
		RETURN_THROWS();
	}
	if (!sharp_async_wait(read_end, false)) {
		sharp_http_cancel(exchange);
		RETURN_THROWS();
	}
	bool ok = false;
	sharp_http_str answer = sharp_http_finish(exchange, &ok);
	zend_string *text = zend_string_init(answer.ptr, answer.len, false);
	sharp_native_str_free(answer);
	if (!ok) {
		zend_throw_exception(spl_ce_RuntimeException, ZSTR_VAL(text), 0);
		zend_string_release(text);
		RETURN_THROWS();
	}
	RETURN_STR(text);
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
