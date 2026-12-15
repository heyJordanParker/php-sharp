/* Spec section 34: see sharp_async.h. */
#include "php.h"
#include "zend_exceptions.h"
#include "zend_generators.h"
#include "ext/spl/spl_exceptions.h"
#include <errno.h>
#include <poll.h>

#include "zend_hrtime.h"
#include "php_sharp.h"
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
static bool sharp_async_stop_pending(void);

ZEND_FUNCTION(Sharp_Internal_claim)
{
	zval *async;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_ZVAL(async)
	ZEND_PARSE_PARAMETERS_END();

	if (sharp_async_stop_pending()) {
		RETURN_THROWS();
	}
	/* A result plain PHP's call gave, or a sync body's, is an Async that has ended. */
	if (Z_TYPE_P(async) != IS_OBJECT || !instanceof_function(Z_OBJCE_P(async), zend_ce_generator)) {
		ZVAL_COPY(return_value, async);
		sharp_async_settled(return_value);
		return;
	}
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

/* The start, the answer and the stop of a call to an I/O driver of ext/sharp's Rust runtime, whose bytes each cross as
 * one string, src/io.rs. */
typedef struct { const char *ptr; size_t len; } sharp_io_str;
extern void *sharp_io_start(sharp_io_str payload, int *read_end);
extern sharp_io_str sharp_io_finish(void *exchange, bool *ok);
extern void sharp_io_cancel(void *exchange);
extern void sharp_native_str_free(sharp_io_str string);

/* A `timeout` a call runs under: the monotonic time it ends at, 0 for one that ends when a fake clock says so, and
 * whether it ended. The frames of a thread nest, the innermost last. */
typedef struct sharp_deadline {
	struct sharp_deadline *outer;
	zend_hrtime_t at;
	bool expired;
	/* It ended during a blocked call, which ran on to its end, and it stops its chain at the chain's next `await`. */
	bool pending;
} sharp_deadline;

ZEND_TLS sharp_deadline *sharp_deadlines;

/* How many drivers run on this thread, so plain PHP's call of an `async` member knows whether a chain runs. */
ZEND_TLS int sharp_async_running;

/* The innermost frame of the chain a blocked call blocks, and every frame out from it, which no deadline of cuts the
 * blocked call: spec section 34, a plain PHP call of an `async` member inside a running chain runs to its end. */
ZEND_TLS sharp_deadline *sharp_blocked_top;

static bool sharp_deadline_blocked(const sharp_deadline *frame);

/* The generator of the chain each blocked call blocks, which ran the plain PHP that made the call, the innermost
 * first: a `scoped` value that chain holds, as `Database.transaction`'s open transaction, holds in the blocked call. */
typedef struct sharp_blocking {
	struct sharp_blocking *outer;
	zend_generator *generator;
} sharp_blocking;

ZEND_TLS sharp_blocking *sharp_blockings;

/* Stops the chain at this `await` when a frame of it, which no blocked call blocks now, ended during a blocked call:
 * the stop unwinds as the end of its `timeout` does, and the frame gives `Err`. */
static bool sharp_async_stop_pending(void)
{
	for (sharp_deadline *frame = sharp_deadlines; frame != NULL; frame = frame->outer) {
		if (frame->pending && !sharp_deadline_blocked(frame)) {
			frame->pending = false;
			zend_throw_graceful_exit();

			return true;
		}
	}

	return false;
}

/* Whether `frame` is one of the frames a blocked call blocks. */
static bool sharp_deadline_blocked(const sharp_deadline *frame)
{
	for (const sharp_deadline *blocked = sharp_blocked_top; blocked != NULL; blocked = blocked->outer) {
		if (blocked == frame) {
			return true;
		}
	}

	return false;
}

/* The soonest frame of the chain whose time has passed, or NULL. */
static sharp_deadline *sharp_async_passed(void)
{
	zend_hrtime_t now = zend_hrtime();
	sharp_deadline *passed = NULL;
	for (sharp_deadline *frame = sharp_deadlines; frame != NULL; frame = frame->outer) {
		if (frame->at != 0 && !frame->expired && frame->at <= now && !sharp_deadline_blocked(frame)) {
			passed = frame;
		}
	}

	return passed;
}

/* The milliseconds until the soonest frame of the chain ends, at least 1, or a large number when none has a time. */
static int sharp_async_next_wait(void)
{
	zend_hrtime_t now = zend_hrtime();
	zend_hrtime_t soonest = 0;
	for (sharp_deadline *frame = sharp_deadlines; frame != NULL; frame = frame->outer) {
		if (frame->at != 0 && !frame->expired && (soonest == 0 || frame->at < soonest) && !sharp_deadline_blocked(frame)) {
			soonest = frame->at;
		}
	}
	if (soonest == 0) {
		return 50;
	}
	zend_hrtime_t left = soonest > now ? (soonest - now) / 1000000 + 1 : 1;

	return left < 50 ? (int) left : 50;
}

typedef enum { SHARP_WAIT_ANSWERED, SHARP_WAIT_TIME_LIMIT, SHARP_WAIT_DEADLINE } sharp_wait_result;

/* Waits until the call wrote its answer, until the request's time limit fired while the worker was not unwinding, or
 * until a frame of the chain ended, and marks that frame. A signal the server's heartbeat sends makes the wait return
 * at once, and the wait returns each 50 milliseconds besides, since the timer of PHP's own limit raises no signal on
 * every platform. */
static sharp_wait_result sharp_async_wait(int read_end, bool unwinding)
{
	struct pollfd watched = { .fd = read_end, .events = POLLIN, .revents = 0 };

	for (;;) {
		int ready = poll(&watched, 1, unwinding ? 50 : sharp_async_next_wait());
		if (ready > 0 || (ready < 0 && errno != EINTR)) {
			return SHARP_WAIT_ANSWERED;
		}
		if (unwinding) {
			continue;
		}
		if (zend_atomic_bool_load_ex(&EG(timed_out))) {
			return SHARP_WAIT_TIME_LIMIT;
		}
		sharp_deadline *passed = sharp_async_passed();
		if (passed != NULL) {
			passed->expired = true;

			return SHARP_WAIT_DEADLINE;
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

/* Stops the call `generator` waits in: its `finally` blocks and its `dispose` run, its `catch` blocks don't. */
static void sharp_async_stop(zend_generator *generator)
{
	zval stop;
	ZVAL_OBJ(&stop, zend_create_graceful_exit());
	if (zend_generator_throw_exception(zend_generator_get_current(generator), &stop) == SUCCESS) {
		zend_generator_resume(generator);
	}
}

/* The frame `levels` out from the innermost one of the chain, which an `expire` request names. */
static sharp_deadline *sharp_async_frame(long levels)
{
	sharp_deadline *frame = sharp_deadlines;
	for (; levels > 0 && frame != NULL; levels--) {
		frame = frame->outer;
	}

	return frame;
}

/* Runs the generator `async` until it returns or its call stops, serving each request it yields. `own` is the frame of
 * the `timeout` it runs under, NULL for a handler's call, and it is on the chain already. A call that stops, for the
 * request's time limit or a frame of the chain that ended, is unwound as the stop of its `await` does it, and an
 * `await` in that cleanup runs to its end. */
static void sharp_async_run(zval *async, sharp_deadline *own, zval *return_value)
{
	zend_generator *generator = (zend_generator *) Z_OBJ_P(async);
	bool unwinding = false;
	bool time_limit = false;
	zval current, valid, next;

	sharp_async_running++;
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

		ZVAL_UNDEF(&next);
		{
			int read_end = -1;
			sharp_io_str payload = { Z_STRVAL(current), Z_STRLEN(current) };
			void *exchange = sharp_io_start(payload, &read_end);
			if (exchange == NULL) {
				zend_string *message = zend_string_init(ZEND_STRL("The I/O driver cannot start a call."), false);
				sharp_async_throw_into(async, message, &next);
				zend_string_release(message);
				zval_ptr_dtor(&next);
				zval_ptr_dtor(&current);
				ZVAL_UNDEF(&current);
				if (!EG(exception)) {
					sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
				}
				continue;
			}
			sharp_wait_result waited = sharp_async_wait(read_end, unwinding);
			if (waited != SHARP_WAIT_ANSWERED) {
				sharp_io_cancel(exchange);
				unwinding = true;
				if (waited == SHARP_WAIT_TIME_LIMIT) {
					time_limit = true;
					zend_atomic_bool_store(&sharp_async_unwinding, true);
					zend_atomic_bool_store(&EG(timed_out), false);
					zend_atomic_bool_store(&EG(vm_interrupt), false);
				}
				sharp_async_stop(generator);
			} else {
				bool ok = false;
				sharp_io_str answer = sharp_io_finish(exchange, &ok);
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
		}
		zval_ptr_dtor(&next);
		zval_ptr_dtor(&current);
		ZVAL_UNDEF(&current);
		if (!EG(exception)) {
			sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
		}
	}
	zval_ptr_dtor(&current);
	sharp_async_running--;
	bool stopped = unwinding || (own != NULL && own->expired);
	if (stopped && EG(exception) && zend_is_graceful_exit(EG(exception))) {
		zend_clear_exception();
	}
	if (time_limit) {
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
	if (stopped) {
		ZVAL_NULL(return_value);
		return;
	}
	sharp_generator_call(async, ZEND_STRL("getreturn"), NULL, return_value);
}

ZEND_API void sharp_async_drive(zval *async, zval *return_value)
{
	sharp_async_run(async, NULL, return_value);
}

/* Spec section 34: plain PHP called an `async` member, which gave the generator `async`, and gets its result there in
 * its place. With no chain running the call starts the request's driver. Inside a running chain it is a blocked call:
 * a driver of its own runs it to its end, and no deadline of the chain cuts it. A deadline that passes meanwhile, or
 * that a fake clock ends, stops the chain at its next `await`. */
/* Gives plain PHP the result `value` of a call it made as plain PHP holds it: each Map and Set in it as its PHP array,
 * and each Bytes as its string, spec sections 12 and 18. */
static void sharp_plain_result(zval *value)
{
	if (EG(exception)) {
		return;
	}
	zval plain;
	sharp_array_of(&plain, value);
	zval_ptr_dtor(value);
	ZVAL_COPY_VALUE(value, &plain);
}

ZEND_API void sharp_async_plain_call(zval *async)
{
	zval call;
	ZVAL_COPY_VALUE(&call, async);
	ZVAL_UNDEF(async);
	if (sharp_async_running == 0) {
		sharp_async_drive(&call, async);
		zval_ptr_dtor(&call);
		if (Z_ISUNDEF_P(async)) {
			ZVAL_NULL(async);
		}
		sharp_plain_result(async);
		return;
	}
	sharp_deadline *outer_blocked = sharp_blocked_top;
	sharp_blocked_top = sharp_deadlines;
	sharp_blocking blocking = { .outer = sharp_blockings, .generator = NULL };
	for (zend_execute_data *frame = EG(current_execute_data); frame != NULL; frame = frame->prev_execute_data) {
		if (frame->func && ZEND_USER_CODE(frame->func->type) && (frame->func->common.fn_flags & ZEND_ACC_GENERATOR)) {
			blocking.generator = (zend_generator *) frame->return_value;
			break;
		}
	}
	sharp_blockings = &blocking;
	sharp_async_drive(&call, async);
	sharp_blockings = blocking.outer;
	zend_hrtime_t now = zend_hrtime();
	for (sharp_deadline *frame = sharp_blocked_top; frame != NULL; frame = frame->outer) {
		if (frame->at != 0 && !frame->expired && frame->at <= now) {
			frame->expired = true;
			frame->pending = true;
		}
	}
	sharp_blocked_top = outer_blocked;
	zval_ptr_dtor(&call);
	if (Z_ISUNDEF_P(async)) {
		ZVAL_NULL(async);
	}
	sharp_plain_result(async);
}

/* `Sharp\Internal\request(string $request): string`: a call a synchronous library member makes on the I/O thread,
 * as the Redis stores make each command. The request's thread sleeps until the I/O thread answers, as it does while a
 * driver serves an `await`, and the answer is returned, or thrown as a RuntimeException of its message. A `timeout`
 * never cuts the call: a deadline that passes while it runs stops its caller at the caller's next `await`. */
ZEND_FUNCTION(Sharp_Internal_request)
{
	zend_string *request;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(request)
	ZEND_PARSE_PARAMETERS_END();

	int read_end = -1;
	sharp_io_str payload = { ZSTR_VAL(request), ZSTR_LEN(request) };
	void *exchange = sharp_io_start(payload, &read_end);
	if (exchange == NULL) {
		zend_throw_exception(spl_ce_RuntimeException, "The I/O thread could not take the request.", 0);
		RETURN_THROWS();
	}
	for (;;) {
		sharp_wait_result waited = sharp_async_wait(read_end, false);
		if (waited == SHARP_WAIT_ANSWERED) {
			break;
		}
		if (waited == SHARP_WAIT_TIME_LIMIT) {
			sharp_io_cancel(exchange);
			zend_timeout();
			RETURN_THROWS();
		}
	}
	bool ok = false;
	sharp_io_str answer = sharp_io_finish(exchange, &ok);
	zend_string *text = zend_string_init(answer.ptr, answer.len, false);
	sharp_native_str_free(answer);
	if (!ok) {
		zend_throw_exception(spl_ce_RuntimeException, ZSTR_VAL(text), 0);
		zend_string_release(text);
		RETURN_THROWS();
	}
	RETURN_STR(text);
}

/* `Sharp\Internal\drive(mixed $async): mixed`: the program's driver. It runs the Async a handler's call gave, and
 * gives what the handler returns. A value that is no generator is a call plain PHP made, which ran to its end and gave
 * its result already, spec section 34, and it gives that value. */
ZEND_FUNCTION(Sharp_Internal_drive)
{
	zval *async;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_ZVAL(async)
	ZEND_PARSE_PARAMETERS_END();

	if (Z_TYPE_P(async) != IS_OBJECT || !instanceof_function(Z_OBJCE_P(async), zend_ce_generator)) {
		RETURN_COPY(async);
	}
	sharp_async_drive(async, return_value);
	/* Plain PHP that drives a call gets its result as plain PHP holds it, as it gets the result of a call it makes
	 * itself: each Map and Set in it as its PHP array, and each Bytes as its string, spec sections 12 and 18. */
	if (!EG(exception) && !sharp_code_at(execute_data->prev_execute_data)) {
		zval plain;

		sharp_array_of(&plain, return_value);
		zval_ptr_dtor(return_value);
		ZVAL_COPY_VALUE(return_value, &plain);
	}
}

/* `Sharp\Internal\timeout(\Generator $async, int $nanoseconds): array`: runs the Async a `timeout` gives under a limit
 * of `nanoseconds` of the machine's clock, or, when it is negative, under the limit a fake clock ends with an `expire`
 * request. It gives `[true, what the call returned]`, or `[false, null]` when the limit ended the call, after the
 * cleanup of the call ran to its end. A limit of an outer `timeout` that ends meanwhile ends this one too, and the
 * outer call stops when this function returns. */
ZEND_FUNCTION(Sharp_Internal_timeout)
{
	zval *async;
	zend_long nanoseconds;

	ZEND_PARSE_PARAMETERS_START(2, 2)
		Z_PARAM_OBJECT_OF_CLASS(async, zend_ce_generator)
		Z_PARAM_LONG(nanoseconds)
	ZEND_PARSE_PARAMETERS_END();

	if (!sharp_async_unstarted((zend_generator *) Z_OBJ_P(async))) {
		zend_throw_exception(spl_ce_LogicException, "An Async runs once, and this one has run or is running.", 0);
		RETURN_THROWS();
	}

	sharp_deadline frame = { .outer = sharp_deadlines, .at = nanoseconds >= 0 ? zend_hrtime() + (zend_hrtime_t) nanoseconds : 0, .expired = false, .pending = false };
	zval value;
	sharp_deadlines = &frame;
	sharp_async_run(async, &frame, &value);
	sharp_deadlines = frame.outer;

	bool outer_expired = false;
	for (sharp_deadline *outer = frame.outer; outer != NULL; outer = outer->outer) {
		outer_expired = outer_expired || (outer->expired && !outer->pending);
	}
	if (EG(exception)) {
		zval_ptr_dtor(&value);
		RETURN_THROWS();
	}
	if (outer_expired) {
		zval_ptr_dtor(&value);
		zend_throw_graceful_exit();
		RETURN_THROWS();
	}

	/* A frame that ended during a blocked call, where the call gave its result with no `await` after it, keeps it. */
	array_init_size(return_value, 2);
	add_next_index_bool(return_value, !frame.expired || frame.pending);
	add_next_index_zval(return_value, &value);
}

/* `Sharp\Internal\expire(int $levels): void`: ends the `timeout` that is `$levels` out from the innermost one, as a fake
 * clock does when a sleep passes its limit, and stops the call that sleeps. */
ZEND_FUNCTION(Sharp_Internal_expire)
{
	zend_long levels;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_LONG(levels)
	ZEND_PARSE_PARAMETERS_END();

	sharp_deadline *ended = sharp_async_frame(levels);
	if (ended == NULL) {
		zend_throw_exception(spl_ce_LogicException, "A fake clock ended a timeout that no call runs under.", 0);
		RETURN_THROWS();
	}
	ended->expired = true;
	if (sharp_deadline_blocked(ended)) {
		ended->pending = true;
		return;
	}
	zend_throw_graceful_exit();
}

/* The values a call chain carries, spec section 34: each `scoped` call holds its keys and values under the generator it
 * gives, and `scopeValue` reads the nearest one up the chain of generators that wait on the running one, so a call
 * awaited inside a transaction's body sees the transaction, and a call another chain makes does not. */
ZEND_TLS HashTable *sharp_scopes;

/* Drops the scopes of calls that ended, which also frees the call each scope held. */
static void sharp_scopes_purge(void)
{
	zend_ulong id;
	zval *held;
	ZEND_HASH_FOREACH_NUM_KEY_VAL(sharp_scopes, id, held) {
		zval *call = zend_hash_str_find(Z_ARRVAL_P(held), ZEND_STRL("call"));
		if (((zend_generator *) Z_OBJ_P(call))->execute_data == NULL) {
			zend_hash_index_del(sharp_scopes, id);
		}
	} ZEND_HASH_FOREACH_END();
}

/* Ends the request's scopes. */
void sharp_scopes_end(void)
{
	if (sharp_scopes != NULL) {
		zend_hash_destroy(sharp_scopes);
		FREE_HASHTABLE(sharp_scopes);
		sharp_scopes = NULL;
	}
}

/* `Sharp\Internal\scoped(string $key, mixed $value, \Generator $call): \Generator`: gives `$call`, which holds `$value`
 * under `$key` for every call it awaits, until it ends. */
ZEND_FUNCTION(Sharp_Internal_scoped)
{
	zend_string *key;
	zval *value, *call;

	ZEND_PARSE_PARAMETERS_START(3, 3)
		Z_PARAM_STR(key)
		Z_PARAM_ZVAL(value)
		Z_PARAM_OBJECT_OF_CLASS(call, zend_ce_generator)
	ZEND_PARSE_PARAMETERS_END();

	if (sharp_scopes == NULL) {
		ALLOC_HASHTABLE(sharp_scopes);
		zend_hash_init(sharp_scopes, 8, NULL, ZVAL_PTR_DTOR, 0);
	}
	sharp_scopes_purge();
	zend_ulong id = (zend_ulong) (uintptr_t) Z_OBJ_P(call);
	zval *held = zend_hash_index_find(sharp_scopes, id);
	if (held == NULL) {
		zval fresh;
		array_init(&fresh);
		add_assoc_zval_ex(&fresh, ZEND_STRL("call"), call);
		Z_ADDREF_P(call);
		zval values;
		array_init(&values);
		add_assoc_zval_ex(&fresh, ZEND_STRL("values"), &values);
		held = zend_hash_index_add_new(sharp_scopes, id, &fresh);
	}
	zval *values = zend_hash_str_find(Z_ARRVAL_P(held), ZEND_STRL("values"));
	Z_TRY_ADDREF_P(value);
	zend_hash_update(Z_ARRVAL_P(values), key, value);

	RETURN_COPY(call);
}

/* The value `key` has for the generator `waited`, or for the nearest generator that waits on it, directly or through
 * others, which `scoped` gave one. */
static zval *sharp_scope_find(zend_generator *waited, zend_string *key, int depth)
{
	if (sharp_scopes == NULL || depth > 4096) {
		return NULL;
	}
	zval *held = zend_hash_index_find(sharp_scopes, (zend_ulong) (uintptr_t) &waited->std);
	if (held != NULL) {
		zval *values = zend_hash_str_find(Z_ARRVAL_P(held), ZEND_STRL("values"));
		zval *found = zend_hash_find(Z_ARRVAL_P(values), key);
		if (found != NULL) {
			return found;
		}
	}
	if (waited->node.children == 1) {
		return sharp_scope_find(waited->node.child.single, key, depth + 1);
	}
	if (waited->node.children > 1) {
		zval *child;
		ZEND_HASH_FOREACH_VAL(waited->node.child.ht, child) {
			zval *found = sharp_scope_find((zend_generator *) Z_PTR_P(child), key, depth + 1);
			if (found != NULL) {
				return found;
			}
		} ZEND_HASH_FOREACH_END();
	}

	return NULL;
}

/* `Sharp\Internal\scopeValue(string $key): mixed`: what the nearest `scoped` call up the chain of the generator that calls
 * it holds under `$key`, null when none does. */
ZEND_FUNCTION(Sharp_Internal_scopeValue)
{
	zend_string *key;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(key)
	ZEND_PARSE_PARAMETERS_END();

	zend_execute_data *caller = execute_data->prev_execute_data;
	if (caller == NULL || caller->func == NULL || !(caller->func->common.fn_flags & ZEND_ACC_GENERATOR)) {
		RETURN_NULL();
	}
	zval *found = sharp_scope_find((zend_generator *) caller->return_value, key, 0);
	for (sharp_blocking *blocking = sharp_blockings; found == NULL && blocking != NULL; blocking = blocking->outer) {
		if (blocking->generator != NULL) {
			found = sharp_scope_find(blocking->generator, key, 0);
		}
	}
	if (found == NULL) {
		RETURN_NULL();
	}
	RETURN_COPY(found);
}
