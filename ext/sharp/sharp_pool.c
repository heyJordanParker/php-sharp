/* The threads list.parallel() runs a list's work on, spec section 12, after rayon's pool: one for the process, one
 * thread for each core, and each thread takes its next item when it is free.
 *
 * Each thread has its own objects, so a value is copied to a thread and back. The caller runs no PHP code while a
 * thread copies from it, so a thread reads the caller's values where they are. An item no thread can run, the caller
 * runs itself: the function has no effects and changes nothing, so running it twice gives the same result. */
#include "php.h"
#include "sharp_pool.h"

#ifdef ZTS

#include <pthread.h>
#include <signal.h>
#include <unistd.h>

#include "php_main.h"
#include "SAPI.h"
#include "zend_closures.h"
#include "zend_enum.h"
#include "zend_exceptions.h"
#include "zend_gc.h"
#include "zend_hrtime.h"
#include "zend_lazy_objects.h"
#include "zend_stream.h"
#include "php_sharp.h"
#include "sharp_table.h"

#define SHARP_POOL_MAX 64
/* How long the caller runs items itself before it asks for threads. */
#define SHARP_POOL_ALONE_NS 1000000
/* How often a waiting caller looks whether its own time is up. */
#define SHARP_POOL_WAIT_NS 10000000
#define SHARP_POOL_STACK (16 * 1024 * 1024)

typedef struct sharp_pool_job sharp_pool_job;

typedef enum {
	SHARP_POOL_RUNNING,
	/* The thread opened its interpreter. */
	SHARP_POOL_READY,
	SHARP_POOL_RESULT,
	SHARP_POOL_STATICS,
} sharp_pool_state;

typedef struct {
	pthread_t thread;
	pthread_cond_t resume;
	sharp_pool_job *job;
	sharp_pool_state state;
	/* What a SHARP_POOL_RESULT hands the caller: the item's index, its result, and the originals of what the thread
	 * copied from the caller, for this item and for the whole job. */
	uint32_t index;
	zval *result;
	HashTable *item_originals, *job_originals;
	/* What a SHARP_POOL_STATICS asks for, and the caller's statics it answers with. */
	zend_string *class_name;
	zval *statics;
	bool copying;
	zend_atomic_bool *vm_interrupt, *timed_out;
} sharp_pool_thread;

struct sharp_pool_job {
	sharp_pool_job *next;
	/* The caller's, read only while it waits. */
	zval *items;
	uint32_t count, taken;
	zval *function;
	const char *bootstrap;
	size_t memory_limit;
	zend_mm_group memory;
	/* Under `lock`. */
	int wanted, attached, ready, copying;
	bool go, stop, exclusive;
	pthread_cond_t for_caller;
};

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t for_work = PTHREAD_COND_INITIALIZER;
static sharp_pool_thread threads[SHARP_POOL_MAX];
static int started, idle;
static sharp_pool_job *jobs;
static bool quit;

/* The pool thread this is, or NULL on any other thread. */
ZEND_TLS sharp_pool_thread *current;
/* Whether the thread runs an item, so a first use of a class's statics takes the caller's. */
ZEND_TLS bool running_item;

bool sharp_pool_thread_runs(void)
{
	return current != NULL;
}

/* Copies. */

typedef struct {
	/* Where a source that was copied before is found: the copy going in, the original coming back. */
	const HashTable *known, *also;
	/* The source to the copy, so one value held twice stays one value. */
	HashTable *seen;
	/* Going in: each copy to the value it was copied from. NULL coming back. */
	HashTable *originals;
	/* Going in: each copy, held so that no write changes it in place and no other value takes its address. */
	HashTable *held;
	/* Whether a typed property whose value can't be copied stays unset, as in what the function captured. */
	bool lenient;
} sharp_pool_copier;

static bool sharp_pool_copy(sharp_pool_copier *copier, zval *to, zval *from);

/* Opcache holds the function's code, which every thread can then run. */
static bool sharp_pool_shares(const zend_function *function)
{
	return function->type == ZEND_USER_FUNCTION && !function->op_array.refcount;
}

static zend_string *sharp_pool_string(const zend_string *string)
{
	return zend_string_init(ZSTR_VAL(string), ZSTR_LEN(string), 0);
}

static zend_class_entry *sharp_pool_class(const zend_string *name)
{
	zend_string *here = sharp_pool_string(name);
	zend_class_entry *ce = zend_lookup_class(here);

	zend_string_release(here);

	return ce;
}

static const sharp_type *sharp_pool_type(const sharp_type *type)
{
	if (!type || sharp_type_is_persistent(type)) {
		return type;
	}

	return sharp_type_list(ZSTR_VAL(type->text), ZSTR_LEN(type->text));
}

/* Records that `to` is this thread's or the caller's copy of `from`, the value at `source`. */
static void sharp_pool_copied(sharp_pool_copier *copier, const void *source, zval *to, zval *from)
{
	zend_hash_index_add(copier->seen, (zend_ulong) (uintptr_t) source, to);
	if (copier->originals) {
		zval held;
		ZVAL_COPY(&held, to);
		zend_hash_next_index_insert(copier->held, &held);
		zend_hash_index_add(copier->originals, (zend_ulong) (uintptr_t) Z_COUNTED_P(to), from);
	}
}

static bool sharp_pool_found(sharp_pool_copier *copier, const void *source, zval *to)
{
	const HashTable *tables[] = {copier->seen, copier->known, copier->also};

	for (int i = 0; i < 3; i++) {
		zval *found = tables[i] ? zend_hash_index_find(tables[i], (zend_ulong) (uintptr_t) source) : NULL;
		if (found) {
			ZVAL_COPY(to, found);

			return true;
		}
	}

	return false;
}

static bool sharp_pool_copy_array(sharp_pool_copier *copier, zval *to, zval *from)
{
	HashTable *source = Z_ARRVAL_P(from);
	zend_ulong index;
	zend_string *key;
	zval *value;

	if (!zend_hash_num_elements(source) && source->nNextFreeElement <= 0) {
		ZVAL_EMPTY_ARRAY(to);

		return true;
	}
	if (sharp_pool_found(copier, source, to)) {
		return true;
	}
	array_init_size(to, zend_hash_num_elements(source));
	if (HT_IS_PACKED(source) && HT_IS_WITHOUT_HOLES(source)) {
		zend_hash_real_init_packed(Z_ARRVAL_P(to));
	}
	ZEND_HASH_FOREACH_KEY_VAL(source, index, key, value) {
		zval copy;
		if (!sharp_pool_copy(copier, &copy, value)) {
			zval_ptr_dtor(to);

			return false;
		}
		if (key) {
			zend_string *owned = sharp_pool_string(key);
			zend_hash_add_new(Z_ARRVAL_P(to), owned, &copy);
			zend_string_release(owned);
		} else {
			zend_hash_index_add_new(Z_ARRVAL_P(to), index, &copy);
		}
	} ZEND_HASH_FOREACH_END();
	Z_ARRVAL_P(to)->nNextFreeElement = source->nNextFreeElement;
	sharp_pool_copied(copier, source, to, from);

	return true;
}

static bool sharp_pool_copy_table(sharp_pool_copier *copier, zend_object *to, zend_object *from)
{
	sharp_table_object *source = sharp_table_object_of(from), *target = sharp_table_object_of(to);

	target->arguments = sharp_pool_type(source->arguments);
	target->unchecked_entries = source->unchecked_entries;
	SHARP_TABLE_FOREACH(&source->table, bucket) {
		zval key, value;
		if (!sharp_pool_copy(copier, &key, &bucket->key)) {
			return false;
		}
		if (!sharp_pool_copy(copier, &value, &bucket->value)) {
			zval_ptr_dtor(&key);

			return false;
		}
		bool put = sharp_table_put(&target->table, &key, &value);
		zval_ptr_dtor(&key);
		zval_ptr_dtor(&value);
		if (!put) {
			return false;
		}
	} SHARP_TABLE_FOREACH_END();

	return true;
}

/* Whether a class keeps state beyond its properties, which a copy would lose: PHP's own classes, and a class that
 * extends one. An exception's state is its properties. */
static bool sharp_pool_keeps_state(const zend_class_entry *ce)
{
	for (; ce; ce = ce->parent) {
		if (ce->type == ZEND_INTERNAL_CLASS && ce != zend_standard_class_def && ce != sharp_ce_struct
				&& ce != zend_ce_exception && ce != zend_ce_error && !instanceof_function(ce, zend_ce_exception)
				&& !instanceof_function(ce, zend_ce_error)) {
			return true;
		}
	}

	return false;
}

/* PHP's BcMath\Number is a number: a copy is one with the same digits and scale. */
static bool sharp_pool_copy_number(sharp_pool_copier *copier, zval *to, zend_object *from, zend_class_entry *ce)
{
	zval digits, *read;

	read = zend_read_property(from->ce, from, ZEND_STRL("value"), true, &digits);
	if (Z_TYPE_P(read) != IS_STRING) {
		return false;
	}
	zval arguments[1];
	ZVAL_NEW_STR(&arguments[0], sharp_pool_string(Z_STR_P(read)));
	bool built = object_init_with_constructor(to, ce, 1, arguments, NULL) == SUCCESS;
	zval_ptr_dtor(&arguments[0]);

	return built;
}

static bool sharp_pool_copy_properties(sharp_pool_copier *copier, zend_object *to, zend_object *from)
{
	zend_class_entry *ce = to->ce;

	for (int i = 0; i < ce->default_properties_count; i++) {
		zval *source = &from->properties_table[i], *target = &to->properties_table[i];
		zval copy;
		ZVAL_UNDEF(&copy);
		if (Z_TYPE_P(source) == IS_PTR) {
			ZVAL_PTR(&copy, (void *) sharp_pool_type(Z_PTR_P(source)));
		} else if (!Z_ISUNDEF_P(source) && !sharp_pool_copy(copier, &copy, source)) {
			const zend_property_info *info = ce->properties_info_table[i];
			if (!copier->lenient || EG(exception) || !info || !ZEND_TYPE_IS_SET(info->type)
					|| (ZEND_TYPE_PURE_MASK(info->type) & MAY_BE_ANY) == MAY_BE_ANY) {
				return false;
			}
			ZVAL_UNDEF(&copy);
		}
		zval_ptr_dtor(target);
		ZVAL_COPY_VALUE(target, &copy);
		Z_PROP_FLAG_P(target) = Z_PROP_FLAG_P(source);
	}

	return true;
}

/* A function in this thread: the caller's compiled code, which opcache shares, under this thread's classes, with
 * copies of what it captured. A function a thread made can't come back, since its code and its classes are its own. */
static bool sharp_pool_copy_closure(sharp_pool_copier *copier, zval *to, zval *from)
{
	zend_class_entry *called = NULL, *scope = NULL, *called_scope = NULL;
	zend_function *source;
	zend_object *bound = NULL;

	if (!copier->originals
			|| Z_OBJ_HANDLER_P(from, get_closure)(Z_OBJ_P(from), &called, &source, &bound, false) != SUCCESS
			|| !sharp_pool_shares(source)) {
		return false;
	}
	if (source->common.scope && !(scope = sharp_pool_class(source->common.scope->name))) {
		return false;
	}
	if (called && !(called_scope = sharp_pool_class(called->name))) {
		return false;
	}
	zval self;
	ZVAL_UNDEF(&self);
	if (bound) {
		zval original;
		ZVAL_OBJ(&original, bound);
		if (!sharp_pool_copy(copier, &self, &original)) {
			return false;
		}
	}

	zend_op_array function;
	memcpy(&function, &source->op_array, sizeof(zend_op_array));
	ZEND_MAP_PTR_INIT(function.run_time_cache, NULL);
	ZEND_MAP_PTR_INIT(function.static_variables_ptr, NULL);
	function.static_variables = NULL;

	bool copied = true;
	HashTable *captured = source->op_array.static_variables
		? ZEND_MAP_PTR_GET(source->op_array.static_variables_ptr) : NULL;
	if (captured) {
		zend_string *name;
		zval *value;

		function.static_variables = zend_new_array(zend_hash_num_elements(captured));
		ZEND_HASH_FOREACH_STR_KEY_VAL(captured, name, value) {
			zval copy;
			if (!sharp_pool_copy(copier, &copy, value)) {
				copied = false;
				break;
			}
			zend_string *owned = sharp_pool_string(name);
			zend_hash_add_new(function.static_variables, owned, &copy);
			zend_string_release(owned);
		} ZEND_HASH_FOREACH_END();
	}
	if (copied) {
		function.function_name = sharp_pool_string(function.function_name);
		zend_create_closure(to, (zend_function *) &function, scope, called_scope,
			Z_ISUNDEF(self) ? NULL : &self);
		zend_string_release(function.function_name);
		sharp_pool_copied(copier, Z_OBJ_P(from), to, from);
	}
	if (function.static_variables) {
		zend_array_release(function.static_variables);
	}
	zval_ptr_dtor(&self);

	return copied;
}

static bool sharp_pool_copy_object(sharp_pool_copier *copier, zval *to, zval *from)
{
	zend_object *source = Z_OBJ_P(from);

	if (sharp_pool_found(copier, source, to)) {
		return true;
	}
	if (source->ce == zend_ce_closure) {
		return sharp_pool_copy_closure(copier, to, from);
	}
	if (zend_object_is_lazy(source)) {
		return false;
	}
	zend_class_entry *ce = sharp_pool_class(source->ce->name);
	if (!ce) {
		return false;
	}
	if (ce->ce_flags & ZEND_ACC_ENUM) {
		zend_object *here = zend_enum_get_case(ce, Z_STR_P(zend_enum_fetch_case_name(source)));
		ZVAL_OBJ_COPY(to, here);

		return true;
	}
	bool table = ce == sharp_ce_map || ce == sharp_ce_set;
	if (!table && ce->type == ZEND_INTERNAL_CLASS && zend_string_equals_literal(ce->name, "BcMath\\Number")) {
		if (!sharp_pool_copy_number(copier, to, source, ce)) {
			return false;
		}
		sharp_pool_copied(copier, source, to, from);

		return true;
	}
	if (!table && (sharp_pool_keeps_state(ce) || object_init_to_build(to, ce) != SUCCESS)) {
		return false;
	}
	if (table) {
		ZVAL_OBJ(to, ce->create_object(ce));
	}
	/* Recorded before its members, so a value that reaches itself is copied once. */
	sharp_pool_copied(copier, source, to, from);
	if (table) {
		return sharp_pool_copy_table(copier, Z_OBJ_P(to), source);
	}
	if (source->properties && ce != zend_standard_class_def
			&& zend_hash_num_elements(source->properties) > (uint32_t) ce->default_properties_count) {
		return false;
	}
	if (ce == zend_standard_class_def && source->properties) {
		zval array, copy;
		ZVAL_ARR(&array, source->properties);
		if (!sharp_pool_copy_array(copier, &copy, &array)) {
			return false;
		}
		Z_OBJ_P(to)->properties = zend_array_dup(Z_ARRVAL(copy));
		zval_ptr_dtor(&copy);

		return true;
	}

	return sharp_pool_copy_properties(copier, Z_OBJ_P(to), source);
}

static bool sharp_pool_copy(sharp_pool_copier *copier, zval *to, zval *from)
{
	bool copied = false;

	ZVAL_DEREF(from);
	switch (Z_TYPE_P(from)) {
		case IS_NULL:
		case IS_FALSE:
		case IS_TRUE:
		case IS_LONG:
		case IS_DOUBLE:
			ZVAL_COPY_VALUE(to, from);

			return true;
		case IS_STRING:
			if (!sharp_pool_found(copier, Z_STR_P(from), to)) {
				ZVAL_NEW_STR(to, sharp_pool_string(Z_STR_P(from)));
				sharp_pool_copied(copier, Z_STR_P(from), to, from);
			}

			return true;
		case IS_ARRAY:
			copied = sharp_pool_copy_array(copier, to, from);
			break;
		case IS_OBJECT:
			copied = sharp_pool_copy_object(copier, to, from);
			break;
		default:
			break;
	}
	if (!copied) {
		/* A half-built object stays in `seen` and `held`, which destroy it. */
		ZVAL_UNDEF(to);
	}

	return copied;
}

/* The thread. */

/* Waits, with `lock` held, until the caller has answered what the thread posted. */
static void sharp_pool_post(sharp_pool_thread *thread, sharp_pool_state state)
{
	thread->state = state;
	pthread_cond_signal(&thread->job->for_caller);
	while (thread->state == state) {
		pthread_cond_wait(&thread->resume, &lock);
	}
}

static void sharp_pool_copying(sharp_pool_thread *thread, bool copying)
{
	pthread_mutex_lock(&lock);
	if (copying) {
		while (thread->job->exclusive) {
			pthread_cond_wait(&thread->resume, &lock);
		}
		thread->job->copying++;
	} else {
		thread->job->copying--;
		pthread_cond_signal(&thread->job->for_caller);
	}
	thread->copying = copying;
	pthread_mutex_unlock(&lock);
}

/* A thread's statics of a class start as the caller's, spec section 6: the caller runs the initial values it has not
 * run yet, and the thread copies what the caller holds. */
static bool sharp_pool_statics(zend_class_entry *ce)
{
	sharp_pool_thread *thread = current;

	if (!thread || !running_item || !ce) {
		return thread && running_item;
	}
	pthread_mutex_lock(&lock);
	thread->class_name = ce->name;
	thread->statics = NULL;
	sharp_pool_post(thread, SHARP_POOL_STATICS);
	zval *statics = thread->statics;
	pthread_mutex_unlock(&lock);
	if (!statics) {
		return false;
	}

	HashTable seen, originals, held;
	zend_hash_init(&seen, 8, NULL, NULL, false);
	zend_hash_init(&originals, 8, NULL, NULL, false);
	zend_hash_init(&held, 8, NULL, ZVAL_PTR_DTOR, false);
	sharp_pool_copier copier = {NULL, NULL, &seen, &originals, &held, false};
	sharp_pool_copying(thread, true);
	for (int i = 0; i < ce->default_static_members_count; i++) {
		zval *target = &CE_STATIC_MEMBERS(ce)[i], *source = &statics[i], copy;
		if (Z_TYPE_P(target) == IS_INDIRECT) {
			continue;
		}
		ZVAL_DEINDIRECT(source);
		if (sharp_pool_copy(&copier, &copy, source)) {
			zval_ptr_dtor(target);
			ZVAL_COPY_VALUE(target, &copy);
		}
	}
	sharp_pool_copying(thread, false);
	zend_hash_destroy(&seen);
	zend_hash_destroy(&originals);
	zend_hash_destroy(&held);

	return true;
}

typedef struct {
	HashTable seen, originals, held;
} sharp_pool_tables;

static void sharp_pool_tables_init(sharp_pool_tables *tables)
{
	zend_hash_init(&tables->seen, 8, NULL, NULL, false);
	zend_hash_init(&tables->originals, 8, NULL, NULL, false);
	zend_hash_init(&tables->held, 8, NULL, ZVAL_PTR_DTOR, false);
}

static void sharp_pool_tables_destroy(sharp_pool_tables *tables)
{
	zend_hash_destroy(&tables->seen);
	zend_hash_destroy(&tables->originals);
	zend_hash_destroy(&tables->held);
}

static void sharp_pool_items(sharp_pool_thread *thread, sharp_pool_tables *captured, zval *closure)
{
	sharp_pool_job *job = thread->job;

	for (;;) {
		pthread_mutex_lock(&lock);
		if (job->stop || job->taken >= job->count) {
			pthread_mutex_unlock(&lock);
			return;
		}
		uint32_t index = job->taken++;
		pthread_mutex_unlock(&lock);

		sharp_pool_tables tables;
		zval item, result;
		sharp_pool_tables_init(&tables);
		sharp_pool_copier copier = {&captured->seen, NULL, &tables.seen, &tables.originals, &tables.held, false};
		ZVAL_UNDEF(&item);
		ZVAL_UNDEF(&result);

		sharp_pool_copying(thread, true);
		bool copied = sharp_pool_copy(&copier, &item, &job->items[index]);
		sharp_pool_copying(thread, false);

		if (copied) {
			running_item = true;
			call_user_function(NULL, NULL, closure, &result, 1, &item);
			running_item = false;
		}

		bool done = copied && !EG(exception) && !Z_ISUNDEF(result);
		if (EG(exception)) {
			zend_clear_exception();
		}
		pthread_mutex_lock(&lock);
		if (done) {
			thread->index = index;
			thread->result = &result;
			thread->item_originals = &tables.originals;
			sharp_pool_post(thread, SHARP_POOL_RESULT);
		} else {
			job->stop = true;
		}
		pthread_mutex_unlock(&lock);

		zval_ptr_dtor(&result);
		zval_ptr_dtor(&item);
		sharp_pool_tables_destroy(&tables);
	}
}

/* One job on this thread: an interpreter of its own, with the app's classes, closed when the list is done. */
static void sharp_pool_serve(sharp_pool_thread *thread)
{
	sharp_pool_job *job = thread->job;

	SG(server_context) = NULL;
	SG(sapi_started) = 0;
	/* The caller times the list: a timer armed here would take the place of its own. */
	EG(timeout_seconds) = 0;
	if (php_request_startup() != SUCCESS) {
		return;
	}
	PG(during_request_startup) = 0;
	SG(headers_sent) = 1;
	SG(request_info).no_headers = 1;
	thread->vm_interrupt = &EG(vm_interrupt);
	thread->timed_out = &EG(timed_out);

	zend_first_try {
		/* A thread's error is the caller's to report, when it runs the item itself. */
		EG(error_reporting) = 0;
		PG(display_errors) = 0;
		PG(log_errors) = 0;
		zend_set_memory_limit(job->memory_limit);
		zend_mm_join_group(&job->memory);

		if (job->bootstrap) {
			zend_file_handle file;
			zend_stream_init_filename(&file, job->bootstrap);
			zend_execute_scripts(ZEND_REQUIRE, NULL, 1, &file);
			zend_destroy_file_handle(&file);
			EG(error_reporting) = 0;
		}

		pthread_mutex_lock(&lock);
		job->ready++;
		if (!job->go) {
			sharp_pool_post(thread, SHARP_POOL_READY);
		}
		bool stop = job->stop || job->taken >= job->count;
		pthread_mutex_unlock(&lock);

		if (!stop && !EG(exception)) {
			sharp_pool_tables captured;
			zval closure;
			sharp_pool_tables_init(&captured);
			ZVAL_UNDEF(&closure);
			thread->job_originals = &captured.originals;

			sharp_pool_copier copier = {NULL, NULL, &captured.seen, &captured.originals, &captured.held, true};
			sharp_pool_copying(thread, true);
			bool made = sharp_pool_copy(&copier, &closure, job->function);
			sharp_pool_copying(thread, false);

			if (made) {
				sharp_pool_items(thread, &captured, &closure);
			} else {
				pthread_mutex_lock(&lock);
				job->stop = true;
				pthread_mutex_unlock(&lock);
			}
			zval_ptr_dtor(&closure);
			sharp_pool_tables_destroy(&captured);
		}
		if (EG(exception)) {
			zend_clear_exception();
		}
	} zend_catch {
		/* Out of memory or out of time: the caller runs what is left. */
		running_item = false;
		if (thread->copying) {
			sharp_pool_copying(thread, false);
		}
		pthread_mutex_lock(&lock);
		job->stop = true;
		pthread_mutex_unlock(&lock);
	} zend_end_try();

	zend_mm_leave_group();
	php_request_shutdown(NULL);
}

static void *sharp_pool_work(void *argument)
{
	sharp_pool_thread *thread = argument;
	sigset_t signals;

	/* A signal sent to the process, as a time limit's is, is for the threads that serve. */
	sigfillset(&signals);
	sigdelset(&signals, SIGSEGV);
	sigdelset(&signals, SIGBUS);
	sigdelset(&signals, SIGFPE);
	sigdelset(&signals, SIGILL);
	sigdelset(&signals, SIGABRT);
	sigdelset(&signals, SIGTRAP);
	pthread_sigmask(SIG_BLOCK, &signals, NULL);

	(void) ts_resource(0);
	ZEND_TSRMLS_CACHE_UPDATE();
	current = thread;

	pthread_mutex_lock(&lock);
	while (!quit) {
		sharp_pool_job *job = jobs;
		while (job && (job->stop || job->taken >= job->count || job->attached >= job->wanted)) {
			job = job->next;
		}
		if (!job) {
			idle++;
			pthread_cond_wait(&for_work, &lock);
			idle--;
			continue;
		}
		job->attached++;
		thread->job = job;
		thread->state = SHARP_POOL_RUNNING;
		pthread_mutex_unlock(&lock);

		sharp_pool_serve(thread);

		pthread_mutex_lock(&lock);
		thread->job = NULL;
		thread->vm_interrupt = NULL;
		job->attached--;
		pthread_cond_signal(&job->for_caller);
	}
	pthread_mutex_unlock(&lock);
	ts_free_thread();

	return NULL;
}

/* The caller. */

/* A value a thread computed for a `lazy` property of its copy is the original's too, unless the original holds one,
 * spec section 6.3. */
static void sharp_pool_lazy(sharp_pool_thread *thread, HashTable *originals)
{
	zend_ulong copy;
	zval *original;

	ZEND_HASH_FOREACH_NUM_KEY_VAL(originals, copy, original) {
		if (Z_TYPE_P(original) != IS_OBJECT) {
			continue;
		}
		zend_object *from = (zend_object *) (uintptr_t) copy, *to = Z_OBJ_P(original);
		zend_string *name;
		const zend_property_info *flag;

		ZEND_HASH_MAP_FOREACH_STR_KEY_PTR(&to->ce->properties_info, name, flag) {
			if (ZSTR_LEN(name) <= strlen("#lazy") || (flag->flags & ZEND_ACC_STATIC)
					|| memcmp(ZSTR_VAL(name) + ZSTR_LEN(name) - strlen("#lazy"), "#lazy", strlen("#lazy")) != 0) {
				continue;
			}
			zend_string *backing = zend_string_init(ZSTR_VAL(name), ZSTR_LEN(name) - strlen("#lazy"), false);
			const zend_property_info *slot = zend_hash_find_ptr(&to->ce->properties_info, backing);
			zend_string_release(backing);
			if (!slot || Z_TYPE_P(OBJ_PROP(from, flag->offset)) != IS_TRUE
					|| Z_TYPE_P(OBJ_PROP(to, flag->offset)) == IS_TRUE) {
				continue;
			}
			HashTable seen;
			zend_hash_init(&seen, 8, NULL, NULL, false);
			sharp_pool_copier copier = {thread->item_originals, thread->job_originals, &seen, NULL, NULL, false};
			zval value;
			if (sharp_pool_copy(&copier, &value, OBJ_PROP(from, slot->offset))) {
				zval_ptr_dtor(OBJ_PROP(to, slot->offset));
				ZVAL_COPY_VALUE(OBJ_PROP(to, slot->offset), &value);
				ZVAL_TRUE(OBJ_PROP(to, flag->offset));
			}
			zend_hash_destroy(&seen);
		} ZEND_HASH_FOREACH_END();
	} ZEND_HASH_FOREACH_END();
}

/* Runs the statics of the class a thread asks for, which no thread copies from while they run. */
static void sharp_pool_answer_statics(sharp_pool_job *job, sharp_pool_thread *thread)
{
	zend_string *name = sharp_pool_string(thread->class_name);
	zend_class_entry *ce = zend_lookup_class(name);
	zend_string_release(name);

	if (ce && zend_update_class_constants(ce) == SUCCESS) {
		if (!CE_STATIC_MEMBERS(ce)) {
			zend_class_init_statics(ce);
		}
		/* A read of one of its own statics runs the static constructors, spec section 6. */
		zend_string *property;
		const zend_property_info *info;
		ZEND_HASH_MAP_FOREACH_STR_KEY_PTR(&ce->properties_info, property, info) {
			if ((info->flags & (ZEND_ACC_STATIC|ZEND_ACC_SHARP_HIDDEN)) == ZEND_ACC_STATIC && info->ce == ce) {
				const zend_class_entry *scope = EG(fake_scope);
				zend_property_info *read;
				EG(fake_scope) = ce;
				zend_std_get_static_property_with_info(ce, property, BP_VAR_IS, &read);
				EG(fake_scope) = scope;
				break;
			}
		} ZEND_HASH_FOREACH_END();
		if (!EG(exception)) {
			thread->statics = CE_STATIC_MEMBERS(ce);
		}
	}
	if (EG(exception)) {
		zend_clear_exception();
	}
}

static bool sharp_pool_interrupted(void)
{
	return zend_atomic_bool_load_ex(&EG(vm_interrupt)) || zend_atomic_bool_load_ex(&EG(timed_out));
}

/* Copies each result the threads hand back, until no thread is on the job. */
static void sharp_pool_wait(sharp_pool_job *job, zval *results)
{
	bool interrupted = false;

	pthread_mutex_lock(&lock);
	job->go = true;
	for (;;) {
		sharp_pool_thread *thread = NULL;
		for (int i = 0; i < started; i++) {
			if (threads[i].job == job && threads[i].state != SHARP_POOL_RUNNING) {
				thread = &threads[i];
				break;
			}
		}
		if (!thread) {
			if (!job->attached) {
				break;
			}
			if (!interrupted && sharp_pool_interrupted()) {
				/* The caller's time is up: each thread stops at its next instruction check. */
				interrupted = true;
				job->stop = true;
				for (int i = 0; i < started; i++) {
					if (threads[i].job == job && threads[i].vm_interrupt) {
						zend_atomic_bool_store_ex(threads[i].timed_out, true);
						zend_atomic_bool_store_ex(threads[i].vm_interrupt, true);
					}
				}
			}
			struct timespec until;
			clock_gettime(CLOCK_REALTIME, &until);
			until.tv_nsec += SHARP_POOL_WAIT_NS;
			if (until.tv_nsec >= 1000000000) {
				until.tv_sec++;
				until.tv_nsec -= 1000000000;
			}
			pthread_cond_timedwait(&job->for_caller, &lock, &until);
			continue;
		}

		if (thread->state == SHARP_POOL_STATICS) {
			job->exclusive = true;
			while (job->copying) {
				pthread_cond_wait(&job->for_caller, &lock);
			}
			pthread_mutex_unlock(&lock);
			sharp_pool_answer_statics(job, thread);
			pthread_mutex_lock(&lock);
			job->exclusive = false;
		} else if (thread->state == SHARP_POOL_RESULT) {
			pthread_mutex_unlock(&lock);
			if (!interrupted) {
				sharp_pool_lazy(thread, thread->item_originals);
				sharp_pool_lazy(thread, thread->job_originals);

				HashTable seen;
				zend_hash_init(&seen, 8, NULL, NULL, false);
				sharp_pool_copier copier = {thread->item_originals, thread->job_originals, &seen, NULL, NULL, false};
				if (!sharp_pool_copy(&copier, &results[thread->index], thread->result)) {
					pthread_mutex_lock(&lock);
					job->stop = true;
					pthread_mutex_unlock(&lock);
					if (EG(exception)) {
						zend_clear_exception();
					}
				}
				zend_hash_destroy(&seen);
				/* The threads take what the caller does not hold of its limit. */
				size_t used = zend_memory_usage(true);
				__atomic_store_n(&job->memory.limit,
					job->memory_limit > used ? job->memory_limit - used : 0, __ATOMIC_RELAXED);
			}
			pthread_mutex_lock(&lock);
		}
		thread->state = SHARP_POOL_RUNNING;
		/* The threads that wait to copy and this one share the condition. */
		for (int i = 0; i < started; i++) {
			if (threads[i].job == job) {
				pthread_cond_signal(&threads[i].resume);
			}
		}
	}
	pthread_mutex_unlock(&lock);
}

static void sharp_pool_start(int wanted)
{
	long cores = sysconf(_SC_NPROCESSORS_ONLN);
	int most = (int) MIN(MAX(cores, 1), SHARP_POOL_MAX);
	pthread_attr_t attributes;

	pthread_attr_init(&attributes);
	pthread_attr_setstacksize(&attributes, SHARP_POOL_STACK);
	while (started < most && idle < wanted) {
		sharp_pool_thread *thread = &threads[started];
		pthread_cond_init(&thread->resume, NULL);
		if (pthread_create(&thread->thread, &attributes, sharp_pool_work, thread) != 0) {
			break;
		}
		started++;
		wanted--;
	}
	pthread_attr_destroy(&attributes);
}

static bool sharp_pool_call(zend_fcall_info_cache *function, zval *result, zval *item)
{
	zend_call_known_fcc(function, result, 1, item, NULL);

	return !EG(exception);
}

void sharp_pool_run(HashTable *items, zend_fcall_info *fci, zend_fcall_info_cache *function, zval *results)
{
	uint32_t count = zend_hash_num_elements(items), next = 0;
	zval *value, *flat = safe_emalloc(count, sizeof(zval), 0);

	ZEND_HASH_FOREACH_VAL(items, value) {
		ZVAL_COPY_VALUE(&flat[next++], value);
	} ZEND_HASH_FOREACH_END();

	const zend_function *code = Z_TYPE(fci->function_name) == IS_OBJECT && Z_OBJCE(fci->function_name) == zend_ce_closure
		? zend_get_closure_method_def(Z_OBJ(fci->function_name)) : NULL;
	uint32_t taken = 0;

	/* A thread runs no list on threads of its own. */
	if (code && !current && sharp_pool_shares(code) && sysconf(_SC_NPROCESSORS_ONLN) > 1) {
		zend_hrtime_t start = zend_hrtime();
		while (taken < count && zend_hrtime() - start < SHARP_POOL_ALONE_NS) {
			if (!sharp_pool_call(function, &results[taken], &flat[taken])) {
				goto done;
			}
			taken++;
		}
		if (count - taken > 1) {
			sharp_pool_job job = {0};
			zend_string *bootstrap = sharp_autoload_of(code->op_array.filename);
			size_t used = zend_memory_usage(true);

			job.items = flat;
			job.count = count;
			job.function = &fci->function_name;
			job.bootstrap = bootstrap ? ZSTR_VAL(bootstrap) : NULL;
			job.memory_limit = PG(memory_limit) < 0 ? (size_t) -1 >> 1 : (size_t) PG(memory_limit);
			job.memory.limit = job.memory_limit > used ? job.memory_limit - used : 0;
			job.wanted = (int) MIN(count - taken, SHARP_POOL_MAX);
			pthread_cond_init(&job.for_caller, NULL);

			bool collects = gc_enable(false);
			pthread_mutex_lock(&lock);
			job.next = jobs;
			jobs = &job;
			job.taken = taken;
			sharp_pool_start(job.wanted);
			pthread_cond_broadcast(&for_work);
			bool failed = false;
			while (job.taken < count && !job.ready && !failed && !sharp_pool_interrupted()) {
				uint32_t index = job.taken++;
				pthread_mutex_unlock(&lock);
				failed = !sharp_pool_call(function, &results[index], &flat[index]);
				pthread_mutex_lock(&lock);
			}
			job.stop = failed;
			pthread_mutex_unlock(&lock);

			sharp_pool_wait(&job, results);

			pthread_mutex_lock(&lock);
			sharp_pool_job **link = &jobs;
			while (*link != &job) {
				link = &(*link)->next;
			}
			*link = job.next;
			pthread_mutex_unlock(&lock);
			pthread_cond_destroy(&job.for_caller);
			if (bootstrap) {
				zend_string_release(bootstrap);
			}
			gc_enable(collects);
		}
	}

	/* What no thread could run, in the list's order, so the first item that throws is the one the caller sees. */
	for (uint32_t i = 0; i < count && !EG(exception); i++) {
		if (Z_ISUNDEF(results[i])) {
			sharp_pool_call(function, &results[i], &flat[i]);
		}
	}
done:
	efree(flat);
}

void sharp_pool_startup(void)
{
	zend_sharp_fill_statics = sharp_pool_statics;
}

void sharp_pool_shutdown(void)
{
	pthread_mutex_lock(&lock);
	quit = true;
	pthread_cond_broadcast(&for_work);
	pthread_mutex_unlock(&lock);
	for (int i = 0; i < started; i++) {
		pthread_join(threads[i].thread, NULL);
		pthread_cond_destroy(&threads[i].resume);
	}
	started = 0;
	quit = false;
}

#else

void sharp_pool_run(HashTable *items, zend_fcall_info *fci, zend_fcall_info_cache *function, zval *results)
{
	uint32_t i = 0;
	zval *value;

	ZEND_HASH_FOREACH_VAL(items, value) {
		zend_call_known_fcc(function, &results[i++], 1, value, NULL);
		if (EG(exception)) {
			break;
		}
	} ZEND_HASH_FOREACH_END();
}

void sharp_pool_startup(void)
{
}

void sharp_pool_shutdown(void)
{
}

#endif
