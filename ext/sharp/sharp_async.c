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
#include "sharp_exceptions.h"
#include "sharp_pool.h"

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
		sharp_throw_invalid_operation("%s", "An Async runs once, and this one has run or is running.");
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
extern void sharp_io_detach(sharp_io_str payload);
extern void sharp_native_str_free(sharp_io_str string);
extern bool sharp_io_configure_log_export(sharp_io_str endpoint, sharp_io_str headers, sharp_io_str service);
extern void sharp_io_export_log(sharp_io_str record);

/* A `timeout` a call runs under: the monotonic time it ends at, 0 for one that ends when a fake clock says so, and
 * whether it ended. The frames of a thread nest, the innermost last. */
typedef struct sharp_deadline {
	struct sharp_deadline *outer;
	zend_hrtime_t at;
	bool expired;
	/* It ended during a blocked call, which ran on to its end, and it stops its chain at the chain's next `await`. */
	bool pending;
} sharp_deadline;

/* The generator of the chain each blocked call blocks, which ran the plain PHP that made the call, the innermost
 * first: a `scoped` value that chain holds, as `Database.transaction`'s open transaction, holds in the blocked call. */
typedef struct sharp_blocking {
	struct sharp_blocking *outer;
	zend_generator *generator;
} sharp_blocking;

/* The calls that run now on this thread. Each driver puts it back as it stood, however its chain ends: a fatal error, or
 * a client that left, ends the request past every line that follows a call. */
typedef struct {
	/* How many drivers run, so plain PHP's call of an `async` member knows whether a chain runs. */
	int drivers;
	sharp_deadline *deadlines;
	/* The innermost frame of the chain a blocked call blocks, and every frame out from it, which no deadline of cuts
	 * the blocked call: spec section 34, a plain PHP call of an `async` member inside a running chain runs to its end. */
	sharp_deadline *blocked_top;
	sharp_blocking *blockings;
	/* The program is stopping, and the driver has not yet stopped its calls. */
	bool stops_program;
} sharp_calls;

ZEND_TLS sharp_calls sharp_running;

/* Whether `frame` is one of the frames a blocked call blocks. */
static bool sharp_deadline_blocked(const sharp_deadline *frame)
{
	for (const sharp_deadline *blocked = sharp_running.blocked_top; blocked != NULL; blocked = blocked->outer) {
		if (blocked == frame) {
			return true;
		}
	}

	return false;
}

/* Stops the chain at this `await` when a frame of it, which no blocked call blocks now, ended during a blocked call:
 * the stop unwinds as the end of its `timeout` does, and the frame gives `Err`. */
static bool sharp_async_stop_pending(void)
{
	for (sharp_deadline *frame = sharp_running.deadlines; frame != NULL; frame = frame->outer) {
		if (frame->pending && !sharp_deadline_blocked(frame)) {
			frame->pending = false;
			zend_throw_graceful_exit();

			return true;
		}
	}

	return false;
}

/* Marks each frame from `top` out whose time passed as ended during a blocked call, which stops its chain at the
 * chain's next `await`. */
static void sharp_deadlines_pend(sharp_deadline *top)
{
	zend_hrtime_t now = zend_hrtime();
	for (sharp_deadline *frame = top; frame != NULL; frame = frame->outer) {
		if (frame->at != 0 && !frame->expired && frame->at <= now) {
			frame->expired = true;
			frame->pending = true;
		}
	}
}

/* The stop of a call: its `finally` blocks and its `dispose` run, its `catch` blocks don't. */
static void sharp_async_stop(zend_generator *generator)
{
	zval stop;
	ZVAL_OBJ(&stop, zend_create_graceful_exit());
	if (zend_generator_throw_exception(zend_generator_get_current(generator), &stop) == SUCCESS) {
		zend_generator_resume(generator);
	}
}

/* The calls of one program that run at once, spec section 34. A task is one call chain: the generator a handler's call
 * gave, a call `Async.parallel` started, or a call a `timeout` runs. Each task waits for the answer of an I/O request,
 * for the tasks it started, or for its turn to run, and the scheduler runs the tasks that have a turn, one at a time,
 * and polls the I/O requests of the others, so the program's thread sleeps only when every call waits. */
typedef enum { SHARP_TASK_READY, SHARP_TASK_IO, SHARP_TASK_WAITING, SHARP_TASK_DONE } sharp_task_state;

/* What a ready task runs next: its generator's first step, a value its request was answered with, an exception its
 * request failed with, or the stop of its call. */
typedef enum { SHARP_RESUME_START, SHARP_RESUME_VALUE, SHARP_RESUME_THROW, SHARP_RESUME_EXIT } sharp_resume;

/* The requests a generator yields besides an I/O string: an array whose first element is one of these. */
#define SHARP_REQUEST_FORK 1
#define SHARP_REQUEST_TIMEOUT 2
#define SHARP_REQUEST_ENTER 3
#define SHARP_REQUEST_LEAVE 4

typedef struct sharp_task sharp_task;
typedef struct sharp_monitor sharp_monitor;

/* The monitor of one object of a `synchronized` class: the call chain that runs in it and how deep it entered, and the
 * tasks that wait for their turn, oldest first. */
struct sharp_monitor {
	sharp_monitor *next;
	zend_object *object;
	sharp_task *owner;
	size_t depth;
	sharp_task **queue;
	size_t queued;
};

struct sharp_task {
	/* The task that waits for this one, NULL for the program's first call, and this task's place among its children. */
	sharp_task *parent;
	size_t slot;
	zval async;
	sharp_task_state state;
	sharp_resume resume;
	zval sent;
	zend_object *thrown;
	void *exchange;
	int read_end;
	/* The innermost `timeout` frame of this call's chain, and the frame a `timeout` made for this task alone. */
	sharp_deadline *frames;
	sharp_deadline *own;
	/* The monitor it waits to enter. */
	sharp_monitor *blocked_on;
	/* Whether its call is being stopped: its cleanup runs, and an `await` in it runs to its end. */
	bool stopping;
	/* Whether its one child is the call of a `timeout`, which gives `[whether it ended in time, its value]`. */
	bool timing;
	/* The calls it started with `Async.parallel`, how many of them started and ended, and how many run at once. */
	sharp_task **children;
	size_t count;
	size_t started;
	size_t finished;
	size_t at_most;
	zval results;
	zend_object *failure;
	/* What ended the task: its value, or the exception its call threw. */
	zval result;
	zend_object *ended;
	/* The scope its call chain builds scoped services in, which it holds: its parent's, or for a program's first call
	 * the running fiber's, until a Scope.run in its chain opens a child of it. */
	sharp_scope *scope;
	/* The step of Sharp.Diagnostics its call chain is in: its parent's when it started, or for a program's first call the
	 * running fiber's. */
	zend_long activity;
};

typedef struct {
	sharp_task **tasks;
	size_t count;
	size_t capacity;
	bool time_limit;
	bool unwinding;
	sharp_monitor *monitors;
	/* The exit a call ran, which ends the program at once, spec section 27, so no call waiting for it gets it. */
	zend_object *exiting;
	/* sharp_stop_program stopped a call, so every call stops and the stop goes on once they ended. */
	bool stops_program;
} sharp_scheduler;

static sharp_task *sharp_task_new(sharp_scheduler *scheduler, sharp_task *parent, size_t slot, zval *async, sharp_deadline *frames)
{
	sharp_task *task = ecalloc(1, sizeof(sharp_task));
	task->parent = parent;
	task->slot = slot;
	ZVAL_COPY(&task->async, async);
	task->state = SHARP_TASK_READY;
	task->resume = SHARP_RESUME_START;
	ZVAL_UNDEF(&task->sent);
	ZVAL_UNDEF(&task->results);
	ZVAL_UNDEF(&task->result);
	task->frames = frames;
	task->scope = parent != NULL ? parent->scope : sharp_scope_current();
	sharp_scope_retain(task->scope);
	task->activity = parent != NULL ? parent->activity : sharp_activity_current();
	if (scheduler->count == scheduler->capacity) {
		scheduler->capacity = scheduler->capacity == 0 ? 8 : scheduler->capacity * 2;
		scheduler->tasks = erealloc(scheduler->tasks, scheduler->capacity * sizeof(sharp_task *));
	}
	scheduler->tasks[scheduler->count++] = task;

	return task;
}

static void sharp_task_free(sharp_task *task)
{
	zval_ptr_dtor(&task->async);
	zval_ptr_dtor(&task->sent);
	zval_ptr_dtor(&task->results);
	zval_ptr_dtor(&task->result);
	if (task->thrown != NULL) {
		OBJ_RELEASE(task->thrown);
	}
	if (task->failure != NULL) {
		OBJ_RELEASE(task->failure);
	}
	if (task->ended != NULL) {
		OBJ_RELEASE(task->ended);
	}
	if (task->exchange != NULL) {
		sharp_io_cancel(task->exchange);
	}
	if (task->children != NULL) {
		efree(task->children);
	}
	if (task->own != NULL) {
		efree(task->own);
	}
	sharp_scope_release(task->scope);
	efree(task);
}

void sharp_task_scope_replace(sharp_scope *from, sharp_scope *to)
{
	sharp_task *task = sharp_task_running();
	if (task == NULL || task->scope != from) {
		return;
	}
	sharp_scope_retain(to);
	task->scope = to;
	sharp_scope_release(from);
}

/* Resumes `task` with the exception `thrown`, which it takes over. */
static void sharp_task_resume_throw(sharp_task *task, zend_object *thrown)
{
	zval_ptr_dtor(&task->sent);
	ZVAL_UNDEF(&task->sent);
	if (task->thrown != NULL) {
		OBJ_RELEASE(task->thrown);
	}
	task->thrown = thrown;
	task->resume = SHARP_RESUME_THROW;
	task->state = SHARP_TASK_READY;
}

/* Resumes `task` with `value`, which it takes over. */
static void sharp_task_resume_value(sharp_task *task, zval *value)
{
	zval_ptr_dtor(&task->sent);
	ZVAL_COPY_VALUE(&task->sent, value);
	task->resume = SHARP_RESUME_VALUE;
	task->state = SHARP_TASK_READY;
}

/* Resumes `task` with null. */
static void sharp_task_resume_null(sharp_task *task)
{
	zval_ptr_dtor(&task->sent);
	ZVAL_NULL(&task->sent);
	task->resume = SHARP_RESUME_VALUE;
	task->state = SHARP_TASK_READY;
}

static void sharp_task_resume_exit(sharp_task *task)
{
	zval_ptr_dtor(&task->sent);
	ZVAL_UNDEF(&task->sent);
	task->resume = SHARP_RESUME_EXIT;
	task->state = SHARP_TASK_READY;
}

/* The task whose chain `task` runs in: the call a `timeout` runs is awaited in sequence by the call that asked for it, so
 * it runs in that call's chain, and each call `Async.parallel` starts is a chain of its own. */
static sharp_task *sharp_chain_root(sharp_task *task)
{
	while (task->parent != NULL && task->parent->timing) {
		task = task->parent;
	}

	return task;
}

static sharp_monitor *sharp_monitor_find(sharp_scheduler *scheduler, zend_object *object)
{
	for (sharp_monitor *monitor = scheduler->monitors; monitor != NULL; monitor = monitor->next) {
		if (monitor->object == object) {
			return monitor;
		}
	}
	sharp_monitor *monitor = ecalloc(1, sizeof(sharp_monitor));
	GC_ADDREF(object);
	monitor->object = object;
	monitor->next = scheduler->monitors;
	scheduler->monitors = monitor;

	return monitor;
}

static void sharp_monitors_free(sharp_scheduler *scheduler)
{
	sharp_monitor *monitor = scheduler->monitors;
	while (monitor != NULL) {
		sharp_monitor *next = monitor->next;
		OBJ_RELEASE(monitor->object);
		if (monitor->queue != NULL) {
			efree(monitor->queue);
		}
		efree(monitor);
		monitor = next;
	}
	scheduler->monitors = NULL;
}

static void sharp_task_resume_value(sharp_task *task, zval *value);

/* Gives `monitor` to the task that waited longest for it. */
static void sharp_monitor_pass(sharp_monitor *monitor)
{
	monitor->owner = NULL;
	monitor->depth = 0;
	if (monitor->queued == 0) {
		return;
	}
	sharp_task *next = monitor->queue[0];
	monitor->queued--;
	memmove(monitor->queue, monitor->queue + 1, monitor->queued * sizeof(sharp_task *));
	monitor->owner = sharp_chain_root(next);
	monitor->depth = 1;
	next->blocked_on = NULL;
	sharp_task_resume_null(next);
}

/* Whether the chain `chain` waits, through a monitor it waits to enter or a call it started and waits for, for the
 * chain `target`. */
static bool sharp_chain_reaches(sharp_scheduler *scheduler, sharp_task *chain, sharp_task *target, int depth)
{
	if (chain == target && depth > 0) {
		return true;
	}
	if (depth > 64) {
		return false;
	}
	for (size_t index = 0; index < scheduler->count; index++) {
		sharp_task *task = scheduler->tasks[index];
		if (task->state == SHARP_TASK_DONE || sharp_chain_root(task) != chain) {
			continue;
		}
		if (task->blocked_on != NULL && task->blocked_on->owner != NULL
			&& sharp_chain_reaches(scheduler, task->blocked_on->owner, target, depth + 1)) {
			return true;
		}
		if (task->children != NULL && task->state == SHARP_TASK_WAITING) {
			for (size_t child = 0; child < task->count; child++) {
				sharp_task *started = task->children[child];
				if (started != NULL && started->state != SHARP_TASK_DONE
					&& sharp_chain_reaches(scheduler, started, target, depth + 1)) {
					return true;
				}
			}
		}
	}

	return false;
}

/* Ends `task` with its call's `value` or the exception `ended`, and gives the task that waits for it its answer. */
static void sharp_task_child_done(sharp_scheduler *scheduler, sharp_task *child);

static void sharp_task_end(sharp_scheduler *scheduler, sharp_task *task, zval *value, zend_object *ended)
{
	task->state = SHARP_TASK_DONE;
	for (sharp_monitor *monitor = scheduler->monitors; monitor != NULL; monitor = monitor->next) {
		if (monitor->owner == task) {
			sharp_monitor_pass(monitor);
		}
	}
	if (ended != NULL) {
		task->ended = ended;
	}
	if (value != NULL) {
		ZVAL_COPY_VALUE(&task->result, value);
	} else {
		ZVAL_NULL(&task->result);
	}
	sharp_task_child_done(scheduler, task);
}

static void sharp_task_start_next(sharp_scheduler *scheduler, sharp_task *parent);
static void sharp_task_stop(sharp_scheduler *scheduler, sharp_task *task);

/* Stops the calls `task` started that run, and drops those that have not started. */
static void sharp_task_stop_children(sharp_scheduler *scheduler, sharp_task *task)
{
	if (task->children == NULL) {
		return;
	}
	size_t skipped = task->count - task->started;
	task->started = task->count;
	task->finished += skipped;
	for (size_t index = 0; index < task->count; index++) {
		sharp_task *child = task->children[index];
		if (child != NULL && child->state != SHARP_TASK_DONE) {
			sharp_task_stop(scheduler, child);
		}
	}
}

/* Stops the call of `task` and of each call it started: they unwind from their `await`, and `task` is done once they are. */
static void sharp_task_stop(sharp_scheduler *scheduler, sharp_task *task)
{
	if (task->state == SHARP_TASK_DONE || task->stopping) {
		return;
	}
	task->stopping = true;
	sharp_task_stop_children(scheduler, task);
	if (task->blocked_on != NULL) {
		sharp_monitor *monitor = task->blocked_on;
		for (size_t index = 0; index < monitor->queued; index++) {
			if (monitor->queue[index] == task) {
				monitor->queued--;
				memmove(monitor->queue + index, monitor->queue + index + 1, (monitor->queued - index) * sizeof(sharp_task *));
				break;
			}
		}
		task->blocked_on = NULL;
		sharp_task_resume_exit(task);
		return;
	}
	switch (task->state) {
		case SHARP_TASK_IO:
			sharp_io_cancel(task->exchange);
			task->exchange = NULL;
			sharp_task_resume_exit(task);
			break;
		case SHARP_TASK_READY:
			if (task->resume == SHARP_RESUME_START) {
				sharp_task_end(scheduler, task, NULL, NULL);
			} else {
				sharp_task_resume_exit(task);
			}
			break;
		default:
			if (task->children != NULL && task->finished == task->count) {
				sharp_task_resume_exit(task);
			}
			break;
	}
}

/* Starts the children of `parent` that its `atMost` lets run, in order. */
static void sharp_task_start_next(sharp_scheduler *scheduler, sharp_task *parent)
{
	(void) scheduler;
	while (parent->started < parent->count && (parent->at_most == 0 || parent->started - parent->finished < parent->at_most)) {
		parent->children[parent->started]->state = SHARP_TASK_READY;
		parent->started++;
	}
}

static void sharp_task_child_done(sharp_scheduler *scheduler, sharp_task *child)
{
	sharp_task *parent = child->parent;
	if (parent == NULL) {
		return;
	}
	if (parent->timing) {
		parent->timing = false;
		if (parent->stopping) {
			sharp_task_resume_exit(parent);
		} else if (child->ended != NULL) {
			GC_ADDREF(child->ended);
			sharp_task_resume_throw(parent, child->ended);
		} else {
			zval answer, value;
			array_init_size(&answer, 2);
			add_next_index_bool(&answer, !child->own->expired || child->own->pending);
			ZVAL_COPY(&value, &child->result);
			add_next_index_zval(&answer, &value);
			sharp_task_resume_value(parent, &answer);
		}

		return;
	}
	zval value;
	ZVAL_COPY(&value, &child->result);
	zend_hash_index_update(Z_ARRVAL(parent->results), child->slot, &value);
	parent->finished++;
	if (child->ended != NULL && parent->failure == NULL && !parent->stopping) {
		GC_ADDREF(child->ended);
		parent->failure = child->ended;
		sharp_task_stop_children(scheduler, parent);
	}
	if (parent->failure == NULL && !parent->stopping) {
		sharp_task_start_next(scheduler, parent);
	}
	if (parent->finished == parent->count && parent->state == SHARP_TASK_WAITING) {
		if (parent->stopping) {
			sharp_task_resume_exit(parent);
		} else if (parent->failure != NULL) {
			zend_object *failure = parent->failure;
			parent->failure = NULL;
			sharp_task_resume_throw(parent, failure);
		} else {
			zval results;
			ZVAL_COPY(&results, &parent->results);
			sharp_task_resume_value(parent, &results);
		}
	}
}

/* Answers a request nothing serves with the error that says so, in the task. */
static void sharp_task_refuse(sharp_task *task, const char *message)
{
	sharp_throw_invalid_operation("%s", message);
	zend_object *failure = EG(exception);
	GC_ADDREF(failure);
	zend_clear_exception();
	sharp_task_resume_throw(task, failure);
}

/* Starts the calls an `Async.parallel` of `task` gave, `request` being `[FORK, atMost, [calls]]`. */
static void sharp_task_fork(sharp_scheduler *scheduler, sharp_task *task, HashTable *request)
{
	zval *at_most = zend_hash_index_find(request, 1);
	zval *calls = zend_hash_index_find(request, 2);
	if (at_most == NULL || calls == NULL || Z_TYPE_P(at_most) != IS_LONG || Z_TYPE_P(calls) != IS_ARRAY) {
		sharp_task_refuse(task, "A generator yielded a fork that holds no calls.");
		return;
	}
	zval *call;
	ZEND_HASH_FOREACH_VAL(Z_ARRVAL_P(calls), call) {
		ZVAL_DEREF(call);
		if (Z_TYPE_P(call) != IS_OBJECT || !instanceof_function(Z_OBJCE_P(call), zend_ce_generator)
			|| !sharp_async_unstarted((zend_generator *) Z_OBJ_P(call))) {
			sharp_task_refuse(task, "An Async runs once, and this one has run or is running.");
			return;
		}
	} ZEND_HASH_FOREACH_END();
	size_t count = zend_hash_num_elements(Z_ARRVAL_P(calls));
	if (count == 0) {
		zval empty;
		array_init(&empty);
		sharp_task_resume_value(task, &empty);
		return;
	}
	task->state = SHARP_TASK_WAITING;
	task->count = count;
	task->started = 0;
	task->finished = 0;
	task->at_most = (size_t) (Z_LVAL_P(at_most) > 0 ? Z_LVAL_P(at_most) : 0);
	zval_ptr_dtor(&task->results);
	array_init_size(&task->results, (uint32_t) count);
	if (task->children != NULL) {
		efree(task->children);
	}
	task->children = safe_emalloc(count, sizeof(sharp_task *), 0);
	size_t slot = 0;
	ZEND_HASH_FOREACH_VAL(Z_ARRVAL_P(calls), call) {
		ZVAL_DEREF(call);
		zval none;
		ZVAL_NULL(&none);
		zend_hash_index_update(Z_ARRVAL(task->results), slot, &none);
		sharp_task *child = sharp_task_new(scheduler, task, slot, call, task->frames);
		child->state = SHARP_TASK_WAITING;
		task->children[slot] = child;
		slot++;
	} ZEND_HASH_FOREACH_END();
	sharp_task_start_next(scheduler, task);
}

/* Starts the call a `timeout` of `task` runs, `request` being `[TIMEOUT, call, nanoseconds]`. */
static void sharp_task_timeout(sharp_scheduler *scheduler, sharp_task *task, HashTable *request)
{
	zval *call = zend_hash_index_find(request, 1);
	zval *nanoseconds = zend_hash_index_find(request, 2);
	if (call == NULL || nanoseconds == NULL || Z_TYPE_P(call) != IS_OBJECT || Z_TYPE_P(nanoseconds) != IS_LONG
		|| !instanceof_function(Z_OBJCE_P(call), zend_ce_generator)) {
		sharp_task_refuse(task, "A generator yielded a timeout that holds no call.");
		return;
	}
	if (!sharp_async_unstarted((zend_generator *) Z_OBJ_P(call))) {
		sharp_task_refuse(task, "An Async runs once, and this one has run or is running.");
		return;
	}
	sharp_deadline *frame = ecalloc(1, sizeof(sharp_deadline));
	frame->outer = task->frames;
	frame->at = Z_LVAL_P(nanoseconds) >= 0 ? zend_hrtime() + (zend_hrtime_t) Z_LVAL_P(nanoseconds) : 0;
	task->state = SHARP_TASK_WAITING;
	task->timing = true;
	sharp_task *child = sharp_task_new(scheduler, task, 0, call, frame);
	child->own = frame;
}

static const char *sharp_object_name(zend_object *object)
{
	return ZSTR_VAL(object->ce->name);
}

/* Answers the `DeadlockError` that names the monitor `monitor` the task `task` waits to enter and, when the chain holds
 * one, the object it holds meanwhile. */
static void sharp_task_deadlock(sharp_scheduler *scheduler, sharp_task *task, sharp_monitor *monitor)
{
	zend_object *held = NULL;
	for (sharp_monitor *other = scheduler->monitors; other != NULL; other = other->next) {
		if (other->owner == sharp_chain_root(task) && other != monitor) {
			held = other->object;
			break;
		}
	}
	if (held != NULL) {
		sharp_throw_exception(ZEND_STRL("DeadlockError"), spl_ce_LogicException, "Deadlock: `%s` waits for `%s`, which is held by a call that waits for `%s`.",
			sharp_object_name(held), sharp_object_name(monitor->object), sharp_object_name(held));
	} else {
		sharp_throw_exception(ZEND_STRL("DeadlockError"), spl_ce_LogicException,
			"Deadlock: `%s` is held by a call that waits for the call that enters it.", sharp_object_name(monitor->object));
	}
	zend_object *failure = EG(exception);
	GC_ADDREF(failure);
	zend_clear_exception();
	sharp_task_resume_throw(task, failure);
}

/* A call enters the object `request` names, `[ENTER, object]`: at once when no call runs in it or its own chain does, and
 * otherwise when the calls before it leave. */
static void sharp_task_enter(sharp_scheduler *scheduler, sharp_task *task, HashTable *request)
{
	zval *object = zend_hash_index_find(request, 1);
	if (object == NULL || Z_TYPE_P(object) != IS_OBJECT) {
		sharp_task_refuse(task, "A generator yielded an enter that names no object.");
		return;
	}
	sharp_monitor *monitor = sharp_monitor_find(scheduler, Z_OBJ_P(object));
	sharp_task *chain = sharp_chain_root(task);
	if (monitor->owner == NULL || monitor->owner == chain) {
		monitor->owner = chain;
		monitor->depth++;
		sharp_task_resume_null(task);
		return;
	}
	if (sharp_chain_reaches(scheduler, monitor->owner, chain, 1)) {
		sharp_task_deadlock(scheduler, task, monitor);
		return;
	}
	monitor->queue = erealloc(monitor->queue, (monitor->queued + 1) * sizeof(sharp_task *));
	monitor->queue[monitor->queued++] = task;
	task->blocked_on = monitor;
	task->state = SHARP_TASK_WAITING;
}

/* A call leaves the object `request` names, `[LEAVE, object]`, and the call that waited longest enters it. */
static void sharp_task_leave(sharp_scheduler *scheduler, sharp_task *task, HashTable *request)
{
	zval *object = zend_hash_index_find(request, 1);
	if (object == NULL || Z_TYPE_P(object) != IS_OBJECT) {
		sharp_task_refuse(task, "A generator yielded a leave that names no object.");
		return;
	}
	sharp_monitor *monitor = sharp_monitor_find(scheduler, Z_OBJ_P(object));
	if (monitor->depth > 0) {
		monitor->depth--;
		if (monitor->depth == 0) {
			sharp_monitor_pass(monitor);
		}
	}
	sharp_task_resume_null(task);
}

/* Hands a string request, `driver\npayload`, to the I/O runtime, and parks `task` until it answers. */
static void sharp_task_request(sharp_task *task, zval *request)
{
	int read_end = -1;
	sharp_io_str payload = { Z_STRVAL_P(request), Z_STRLEN_P(request) };
	void *exchange = sharp_io_start(payload, &read_end);
	if (exchange == NULL) {
		sharp_task_refuse(task, "The I/O driver cannot start a call.");
		return;
	}
	task->exchange = exchange;
	task->read_end = read_end;
	task->state = SHARP_TASK_IO;
}

/* Serves what `task`'s generator yielded. */
static void sharp_task_dispatch(sharp_scheduler *scheduler, sharp_task *task, zval *current)
{
	if (Z_TYPE_P(current) == IS_STRING) {
		sharp_task_request(task, current);
		return;
	}
	if (Z_TYPE_P(current) == IS_ARRAY) {
		zval *kind = zend_hash_index_find(Z_ARRVAL_P(current), 0);
		if (kind != NULL && Z_TYPE_P(kind) == IS_LONG && Z_LVAL_P(kind) == SHARP_REQUEST_FORK) {
			sharp_task_fork(scheduler, task, Z_ARRVAL_P(current));
			return;
		}
		if (kind != NULL && Z_TYPE_P(kind) == IS_LONG && Z_LVAL_P(kind) == SHARP_REQUEST_TIMEOUT) {
			sharp_task_timeout(scheduler, task, Z_ARRVAL_P(current));
			return;
		}
		if (kind != NULL && Z_TYPE_P(kind) == IS_LONG && Z_LVAL_P(kind) == SHARP_REQUEST_ENTER) {
			sharp_task_enter(scheduler, task, Z_ARRVAL_P(current));
			return;
		}
		if (kind != NULL && Z_TYPE_P(kind) == IS_LONG && Z_LVAL_P(kind) == SHARP_REQUEST_LEAVE) {
			sharp_task_leave(scheduler, task, Z_ARRVAL_P(current));
			return;
		}
	}
	sharp_task_refuse(task, "A generator yielded a value no driver serves.");
}

/* Runs `task`'s generator one step, from the resume it has, until it yields a request or ends. */
static void sharp_task_step(sharp_scheduler *scheduler, sharp_task *task)
{
	sharp_deadline *saved_frames = sharp_running.deadlines;
	sharp_task *saved_task = sharp_task_running();
	sharp_scope *saved_scope = sharp_scope_current();
	zend_long saved_activity = sharp_activity_current();
	sharp_running.deadlines = task->frames;
	sharp_task_set_running(task);
	sharp_scope_set_current(task->scope);
	sharp_activity_set_current(task->activity);
	zval *async = &task->async;
	zval next, valid, current;
	ZVAL_UNDEF(&next);
	ZVAL_UNDEF(&current);
	task->state = SHARP_TASK_WAITING;
	switch (task->resume) {
		case SHARP_RESUME_START:
			break;
		case SHARP_RESUME_VALUE:
			sharp_generator_call(async, ZEND_STRL("send"), &task->sent, &next);
			break;
		case SHARP_RESUME_THROW: {
			zval thrown;
			ZVAL_OBJ_COPY(&thrown, task->thrown);
			sharp_generator_call(async, ZEND_STRL("throw"), &thrown, &next);
			zval_ptr_dtor(&thrown);
			break;
		}
		case SHARP_RESUME_EXIT:
			sharp_async_stop((zend_generator *) Z_OBJ_P(async));
			break;
	}
	zval_ptr_dtor(&next);
	zval_ptr_dtor(&task->sent);
	ZVAL_UNDEF(&task->sent);
	bool running = false;
	if (!EG(exception)) {
		ZVAL_UNDEF(&valid);
		sharp_generator_call(async, ZEND_STRL("valid"), NULL, &valid);
		running = !EG(exception) && zend_is_true(&valid);
		zval_ptr_dtor(&valid);
	}
	if (running) {
		sharp_generator_call(async, ZEND_STRL("current"), NULL, &current);
	}
	sharp_running.deadlines = saved_frames;
	sharp_task_set_running(saved_task);
	sharp_scope_set_current(saved_scope);
	task->activity = sharp_activity_current();
	sharp_activity_set_current(saved_activity);
	if (EG(exception)) {
		zend_object *exception = EG(exception);
		GC_ADDREF(exception);
		zend_clear_exception();
		if (zend_is_graceful_exit(exception)) {
			OBJ_RELEASE(exception);
			bool stops_program = sharp_running.stops_program;
			sharp_running.stops_program = false;
			sharp_task_end(scheduler, task, NULL, NULL);
			/* Every call of the program stops, so none takes this call's end for a result of its own. */
			if (stops_program) {
				scheduler->stops_program = true;
				sharp_task_stop(scheduler, scheduler->tasks[0]);
			}
		} else if (zend_is_unwind_exit(exception)) {
			task->state = SHARP_TASK_DONE;
			if (scheduler->exiting == NULL) {
				scheduler->exiting = exception;
			} else {
				OBJ_RELEASE(exception);
			}
		} else {
			sharp_task_end(scheduler, task, NULL, exception);
		}
		zval_ptr_dtor(&current);
		return;
	}
	if (!running) {
		zval returned;
		ZVAL_UNDEF(&returned);
		if (!task->stopping) {
			sharp_generator_call(async, ZEND_STRL("getreturn"), NULL, &returned);
		}
		if (EG(exception)) {
			zend_object *exception = EG(exception);
			GC_ADDREF(exception);
			zend_clear_exception();
			sharp_task_end(scheduler, task, NULL, exception);
		} else {
			sharp_task_end(scheduler, task, Z_TYPE(returned) == IS_UNDEF ? NULL : &returned, NULL);
		}
		return;
	}
	sharp_task_dispatch(scheduler, task, &current);
	zval_ptr_dtor(&current);
}

/* The most milliseconds a wait for an answer sleeps, or -1 to sleep until it comes. While PHP's own limit is armed, or
 * on a pool's thread, whose caller ends it, the request's time can end with no signal reaching this thread, so it wakes
 * each 50 to read EG(timed_out). Otherwise nothing sets it, and a waiting program uses no CPU. */
static int sharp_longest_sleep(void)
{
	if (sharp_activities_watched()) {
		return 25;
	}

	return EG(timeout_seconds) != 0 || sharp_pool_thread_runs() ? 50 : -1;
}

/* The milliseconds the wait for an answer may last: until the soonest frame of a running call ends, at most
 * sharp_longest_sleep's. */
static int sharp_scheduler_next_wait(sharp_scheduler *scheduler)
{
	zend_hrtime_t now = zend_hrtime();
	zend_hrtime_t soonest = 0;
	for (size_t index = 0; index < scheduler->count; index++) {
		sharp_task *task = scheduler->tasks[index];
		if (task->state == SHARP_TASK_DONE) {
			continue;
		}
		for (sharp_deadline *frame = task->frames; frame != NULL; frame = frame->outer) {
			if (frame->at != 0 && !frame->expired && (soonest == 0 || frame->at < soonest) && !sharp_deadline_blocked(frame)) {
				soonest = frame->at;
			}
		}
	}
	int longest = sharp_longest_sleep();
	if (soonest == 0) {
		return longest;
	}
	zend_hrtime_t left = soonest > now ? (soonest - now) / 1000000 + 1 : 1;
	if (longest < 0) {
		longest = INT_MAX;
	}

	return left < (zend_hrtime_t) longest ? (int) left : longest;
}

/* Ends the frames whose time passed, and stops the calls that run under a frame that ended. */
static void sharp_scheduler_expire(sharp_scheduler *scheduler)
{
	zend_hrtime_t now = zend_hrtime();
	for (size_t index = 0; index < scheduler->count; index++) {
		sharp_task *task = scheduler->tasks[index];
		if (task->state == SHARP_TASK_DONE) {
			continue;
		}
		for (sharp_deadline *frame = task->frames; frame != NULL; frame = frame->outer) {
			if (frame->at != 0 && !frame->expired && frame->at <= now && !sharp_deadline_blocked(frame)) {
				frame->expired = true;
			}
		}
	}
	for (size_t index = 0; index < scheduler->count; index++) {
		sharp_task *task = scheduler->tasks[index];
		if (task->state == SHARP_TASK_DONE || task->stopping) {
			continue;
		}
		for (sharp_deadline *frame = task->frames; frame != NULL; frame = frame->outer) {
			/* A frame that ended during a blocked call stops its chain at the chain's next `await`, from `claim`. */
			if (frame->expired && !frame->pending) {
				sharp_task_stop(scheduler, task);
				break;
			}
		}
	}
}

/* Waits until a call's I/O answers, a frame ends or the request's time limit fires, and gives each answer to its task. */
static void sharp_scheduler_wait(sharp_scheduler *scheduler)
{
	size_t io = 0;
	struct pollfd *watched = safe_emalloc(scheduler->count + 1, sizeof(struct pollfd), 0);
	sharp_task **waiting = safe_emalloc(scheduler->count + 1, sizeof(sharp_task *), 0);
	for (size_t index = 0; index < scheduler->count; index++) {
		sharp_task *task = scheduler->tasks[index];
		if (task->state == SHARP_TASK_IO) {
			watched[io].fd = task->read_end;
			watched[io].events = POLLIN;
			watched[io].revents = 0;
			waiting[io] = task;
			io++;
		}
	}
	int ready = poll(watched, (nfds_t) io, scheduler->unwinding ? 50 : sharp_scheduler_next_wait(scheduler));
	/* A signal's handler runs between two opcodes, and a wait has none, so it runs here: `sharp test` asks a case at its
	 * limit where it is while its query still runs. */
	if (ready < 0 && errno == EINTR && !scheduler->unwinding && zend_interrupt_function != NULL
			&& zend_atomic_bool_exchange_ex(&EG(vm_interrupt), false)) {
		zend_interrupt_function(EG(current_execute_data));
	}
	if (ready > 0) {
		for (size_t index = 0; index < io; index++) {
			if (watched[index].revents == 0) {
				continue;
			}
			sharp_task *task = waiting[index];
			bool ok = false;
			sharp_io_str answer = sharp_io_finish(task->exchange, &ok);
			task->exchange = NULL;
			zend_string *text = zend_string_init(answer.ptr, answer.len, false);
			sharp_native_str_free(answer);
			if (ok) {
				zval sent;
				ZVAL_STR(&sent, text);
				sharp_task_resume_value(task, &sent);
			} else {
				sharp_throw_io("%s", ZSTR_VAL(text));
				zend_object *failure = EG(exception);
				GC_ADDREF(failure);
				zend_clear_exception();
				zend_string_release(text);
				sharp_task_resume_throw(task, failure);
			}
		}
	} else if (!scheduler->unwinding && zend_atomic_bool_load_ex(&EG(timed_out))) {
		scheduler->time_limit = true;
		scheduler->unwinding = true;
		zend_atomic_bool_store(&sharp_async_unwinding, true);
		zend_atomic_bool_store(&EG(timed_out), false);
		zend_atomic_bool_store(&EG(vm_interrupt), false);
		sharp_task_stop(scheduler, scheduler->tasks[0]);
	}
	/* A step past its limit ends the request it waits for, which ends the program or the query the request runs. */
	for (size_t index = 0; index < io; index++) {
		sharp_task *task = waiting[index];
		if (scheduler->unwinding || task->state != SHARP_TASK_IO) {
			continue;
		}
		zend_object *expired = sharp_activity_expired(task->activity);
		if (expired != NULL) {
			sharp_io_cancel(task->exchange);
			task->exchange = NULL;
			sharp_task_resume_throw(task, expired);
		}
	}
	efree(watched);
	efree(waiting);
}

/* Runs `scheduler`'s calls until `root` ended or one exits, waiting for the I/O they started. */
static void sharp_scheduler_run(sharp_scheduler *scheduler, sharp_task *root)
{
	for (;;) {
		/* The first ready task in start order runs next, so the calls a stop wakes run their cleanup in their order. */
		bool ran = false;
		for (size_t index = 0; index < scheduler->count; index++) {
			sharp_task *task = scheduler->tasks[index];
			if (task->state == SHARP_TASK_READY) {
				sharp_task_step(scheduler, task);
				ran = true;
				break;
			}
		}
		sharp_scheduler_expire(scheduler);
		if (root->state == SHARP_TASK_DONE || scheduler->exiting != NULL) {
			break;
		}
		if (ran) {
			continue;
		}
		/* A frame that ended stops its calls, which makes them ready. */
		bool ready = false;
		bool waits = false;
		for (size_t index = 0; index < scheduler->count; index++) {
			ready = ready || scheduler->tasks[index]->state == SHARP_TASK_READY;
			waits = waits || scheduler->tasks[index]->state == SHARP_TASK_IO;
		}
		if (ready) {
			continue;
		}
		if (!waits) {
			sharp_throw_invalid_operation("%s", "Every call waits for another call, so none can run.");
			break;
		}
		sharp_scheduler_wait(scheduler);
	}
}

ZEND_API ZEND_COLD void sharp_stop_program(void)
{
	sharp_running.stops_program = true;
	zend_throw_exception_internal(zend_create_graceful_exit());
}

/* Runs the generator `async` as the program's first call until it and every call it started ended, serving each
 * request a call yields. A call that stops, for the request's time limit or a frame that ended, unwinds as the stop of
 * its `await` does it, and an `await` in that cleanup runs to its end. */
ZEND_API void sharp_async_drive(zval *async, zval *return_value)
{
	sharp_scheduler scheduler = { NULL, 0, 0, false, false, NULL, NULL, false };
	sharp_task *root = sharp_task_new(&scheduler, NULL, 0, async, sharp_running.deadlines);
	const sharp_calls entered = sharp_running;
	sharp_task *entered_task = sharp_task_running();
	sharp_scope *entered_scope = sharp_scope_current();

	sharp_running.drivers++;
	sharp_running.stops_program = false;

	zend_try {
		sharp_scheduler_run(&scheduler, root);
	} zend_catch {
		sharp_running = entered;
		sharp_task_set_running(entered_task);
		sharp_scope_set_current(entered_scope);
		zend_atomic_bool_store(&sharp_async_unwinding, false);
		zend_bailout();
	} zend_end_try();
	sharp_running = entered;
	if (scheduler.time_limit) {
		if (EG(exception)) {
			zend_clear_exception();
		}
		zend_atomic_bool_store(&sharp_async_unwinding, false);
		zend_timeout();
		ZVAL_NULL(return_value);
	} else if (scheduler.stops_program && !EG(exception) && scheduler.exiting == NULL) {
		/* The stop goes on into the code that drives these calls. */
		sharp_stop_program();
		ZVAL_NULL(return_value);
	} else if (scheduler.exiting != NULL) {
		zend_throw_exception_internal(scheduler.exiting);
		ZVAL_NULL(return_value);
	} else if (EG(exception)) {
		ZVAL_NULL(return_value);
	} else if (root->ended != NULL) {
		GC_ADDREF(root->ended);
		zend_throw_exception_internal(root->ended);
		ZVAL_NULL(return_value);
	} else {
		ZVAL_COPY(return_value, &root->result);
	}
	for (size_t index = 0; index < scheduler.count; index++) {
		sharp_task_free(scheduler.tasks[index]);
	}
	sharp_monitors_free(&scheduler);
	if (scheduler.tasks != NULL) {
		efree(scheduler.tasks);
	}
}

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

/* Spec section 34: plain PHP called an `async` member, which gave the generator `async`, and gets its result there in
 * its place. With no chain running the call starts the request's driver. Inside a running chain it is a blocked call:
 * a driver of its own runs it to its end, and no deadline of the chain cuts it. A deadline that passes meanwhile, or
 * that a fake clock ends, stops the chain at its next `await`. */
ZEND_API void sharp_async_plain_call(zval *async)
{
	zval call;
	ZVAL_COPY_VALUE(&call, async);
	ZVAL_UNDEF(async);
	if (sharp_running.drivers == 0) {
		sharp_async_drive(&call, async);
		zval_ptr_dtor(&call);
		if (Z_ISUNDEF_P(async)) {
			ZVAL_NULL(async);
		}
		sharp_plain_result(async);
		return;
	}
	sharp_deadline *outer_blocked = sharp_running.blocked_top;
	sharp_running.blocked_top = sharp_running.deadlines;
	sharp_blocking blocking = { .outer = sharp_running.blockings, .generator = NULL };
	for (zend_execute_data *frame = EG(current_execute_data); frame != NULL; frame = frame->prev_execute_data) {
		if (frame->func && ZEND_USER_CODE(frame->func->type) && (frame->func->common.fn_flags & ZEND_ACC_GENERATOR)) {
			blocking.generator = (zend_generator *) frame->return_value;
			break;
		}
	}
	sharp_running.blockings = &blocking;
	sharp_async_drive(&call, async);
	sharp_running.blockings = blocking.outer;
	sharp_deadlines_pend(sharp_running.blocked_top);
	sharp_running.blocked_top = outer_blocked;
	zval_ptr_dtor(&call);
	if (Z_ISUNDEF_P(async)) {
		ZVAL_NULL(async);
	}
	sharp_plain_result(async);
}

/* A call a synchronous library member makes on the I/O thread. The request's thread sleeps until the I/O thread
 * answers, as it does while a driver serves an `await`, and the answer is returned, or thrown as a RuntimeException of
 * its message. A `timeout` never cuts the call: a deadline that passes while it runs stops its caller at the caller's
 * next `await`. */
static void sharp_io_request(zend_string *request, zval *return_value)
{
	int read_end = -1;
	sharp_io_str payload = { ZSTR_VAL(request), ZSTR_LEN(request) };
	void *exchange = sharp_io_start(payload, &read_end);
	if (exchange == NULL) {
		sharp_throw_io("%s", "The I/O thread could not take the request.");
		return;
	}
	struct pollfd watched = { .fd = read_end, .events = POLLIN, .revents = 0 };
	for (;;) {
		int ready = poll(&watched, 1, sharp_longest_sleep());
		if (ready > 0 || (ready < 0 && errno != EINTR)) {
			break;
		}
		if (zend_atomic_bool_load_ex(&EG(timed_out))) {
			sharp_io_cancel(exchange);
			zend_timeout();
			return;
		}
	}
	sharp_deadlines_pend(sharp_running.deadlines);
	bool ok = false;
	sharp_io_str answer = sharp_io_finish(exchange, &ok);
	zend_string *text = zend_string_init(answer.ptr, answer.len, false);
	sharp_native_str_free(answer);
	if (!ok) {
		sharp_throw_io("%s", ZSTR_VAL(text));
		zend_string_release(text);
		return;
	}
	RETURN_STR(text);
}

/* `Sharp\Internal\request(string $request): string`: what the Redis stores make each command with. */
ZEND_FUNCTION(Sharp_Internal_request)
{
	zend_string *request;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(request)
	ZEND_PARSE_PARAMETERS_END();

	sharp_io_request(request, return_value);
}

static zend_string *sharp_http_step(const zend_string *step)
{
	return zend_string_concat2(ZEND_STRL("http\n"), ZSTR_VAL(step), ZSTR_LEN(step));
}

/* `Sharp\Internal\http(string $step): string`: a step of an exchange with another server, which a response's stream
 * makes as a loop reads it. */
ZEND_FUNCTION(Sharp_Internal_http)
{
	zend_string *step;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(step)
	ZEND_PARSE_PARAMETERS_END();

	zend_string *request = sharp_http_step(step);
	sharp_io_request(request, return_value);
	zend_string_release(request);
}

static int sharp_http_closing;

static void sharp_http_closing_end(zend_resource *closing)
{
	zend_string *request = closing->ptr;
	sharp_io_detach((sharp_io_str) { ZSTR_VAL(request), ZSTR_LEN(request) });
	zend_string_release(request);
}

/* `Sharp\Internal\httpClosing(string $step): mixed`: a value that makes `$step` once nothing holds it, so an exchange
 * ends with the code that holds its value, however that code ends. */
ZEND_FUNCTION(Sharp_Internal_httpClosing)
{
	zend_string *step;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(step)
	ZEND_PARSE_PARAMETERS_END();

	RETURN_RES(zend_register_resource(sharp_http_step(step), sharp_http_closing));
}

void sharp_async_startup(int module_number)
{
	sharp_http_closing = zend_register_list_destructors_ex(sharp_http_closing_end, NULL, "http exchange", module_number);
}

/* `Sharp\Internal\configureLogExport(string $endpoint, string $headers, string $serviceName): void`: where the I/O
 * thread exports the log records `exportLog` hands it over OTLP, the headers as `name: value` lines. */
ZEND_FUNCTION(Sharp_Internal_configureLogExport)
{
	zend_string *endpoint;
	zend_string *headers;
	zend_string *service;

	ZEND_PARSE_PARAMETERS_START(3, 3)
		Z_PARAM_STR(endpoint)
		Z_PARAM_STR(headers)
		Z_PARAM_STR(service)
	ZEND_PARSE_PARAMETERS_END();

	sharp_io_str endpoint_str = { ZSTR_VAL(endpoint), ZSTR_LEN(endpoint) };
	sharp_io_str headers_str = { ZSTR_VAL(headers), ZSTR_LEN(headers) };
	sharp_io_str service_str = { ZSTR_VAL(service), ZSTR_LEN(service) };
	if (!sharp_io_configure_log_export(endpoint_str, headers_str, service_str)) {
		sharp_throw_io("%s", "The I/O thread could not take the log export.");
		RETURN_THROWS();
	}
}

/* `Sharp\Internal\exportLog(string $record): void`: hands one encoded OTLP `LogRecord` to the I/O thread's queue and
 * returns at once. */
ZEND_FUNCTION(Sharp_Internal_exportLog)
{
	zend_string *record;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(record)
	ZEND_PARSE_PARAMETERS_END();

	sharp_io_str record_str = { ZSTR_VAL(record), ZSTR_LEN(record) };
	sharp_io_export_log(record_str);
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

/* The frame `levels` out from the innermost one of the running call's chain, which an `expire` names. */
static sharp_deadline *sharp_async_frame(long levels)
{
	sharp_deadline *frame = sharp_running.deadlines;
	for (; levels > 0 && frame != NULL; levels--) {
		frame = frame->outer;
	}

	return frame;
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
		sharp_throw_invalid_operation("%s", "A fake clock ended a timeout that no call runs under.");
		RETURN_THROWS();
	}
	ended->expired = true;
	if (sharp_deadline_blocked(ended)) {
		ended->pending = true;
		return;
	}
	sharp_task *running = sharp_task_running();
	if (running != NULL) {
		running->stopping = true;
	}
	zend_throw_graceful_exit();
}

/* The values a call chain carries, spec section 34: each `scoped` call holds its keys and values under the generator it
 * gives, and `scopeValue` reads the nearest one up the chain of generators that wait on the running one, on into the
 * task that waits for its task, so each call a transaction's body makes sees the transaction, and no other call does. */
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

/* What the nearest `scoped` call up the chain of the generator that runs `execute_data`'s caller holds under `key`,
 * NULL when none does. A caller that is no generator, as `DbSet.add`, reads what the generator that called it holds. */
zval *sharp_scope_value(zend_execute_data *execute_data, zend_string *key)
{
	zend_execute_data *caller = execute_data->prev_execute_data;
	while (caller != NULL && (caller->func == NULL || !(caller->func->common.fn_flags & ZEND_ACC_GENERATOR))) {
		caller = caller->prev_execute_data;
	}
	zval *found = caller == NULL ? NULL : sharp_scope_find((zend_generator *) caller->return_value, key, 0);
	for (sharp_task *task = sharp_task_running(); found == NULL && task != NULL && task->parent != NULL; task = task->parent) {
		found = sharp_scope_find(zend_generator_get_current((zend_generator *) Z_OBJ(task->parent->async)), key, 0);
	}
	for (sharp_blocking *blocking = sharp_running.blockings; found == NULL && blocking != NULL; blocking = blocking->outer) {
		if (blocking->generator != NULL) {
			found = sharp_scope_find(blocking->generator, key, 0);
		}
	}

	return found;
}

/* `Sharp\Internal\scopeValue(string $key): mixed`: what `sharp_scope_value` finds for the code that calls it, null when
 * it finds nothing. */
ZEND_FUNCTION(Sharp_Internal_scopeValue)
{
	zend_string *key;

	ZEND_PARSE_PARAMETERS_START(1, 1)
		Z_PARAM_STR(key)
	ZEND_PARSE_PARAMETERS_END();

	zval *found = sharp_scope_value(execute_data, key);
	if (found == NULL) {
		RETURN_NULL();
	}
	RETURN_COPY(found);
}
