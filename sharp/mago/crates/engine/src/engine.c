#include <stddef.h>

#include <sapi/embed/php_embed.h>
#include <main/php_main.h>
#include <main/php_ini.h>
#include <main/php_variables.h>
#include <main/fopen_wrappers.h>
#include <main/php_streams.h>
#include <main/streams/php_stream_plain_wrapper.h>
#include <Zend/zend_API.h>
#include <Zend/zend_exceptions.h>
#include <Zend/zend_interfaces.h>
#include <Zend/zend_observer.h>
#include <ext/spl/spl_exceptions.h>

_Static_assert(sizeof(zval) == 16, "mago-engine's Zval holds a zval in 16 bytes");

/* A build with AddressSanitizer frees the engine's module at exit, so LeakSanitizer reports only real leaks. Every other
 * build leaves it to the process's end, which gives the memory back, as a release clang does. */
#if defined(__SANITIZE_ADDRESS__)
#define ENGINE_FREES_AT_EXIT 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define ENGINE_FREES_AT_EXIT 1
#endif
#endif
#ifdef ENGINE_FREES_AT_EXIT
#include <pthread.h>
#include <time.h>
#endif

#ifdef __APPLE__
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>

/* curl's archive calls these two framework functions, to read the system's proxy settings. mago links no framework,
 * so a start loads none: each loads its framework on its first call, and a framework that fails to load stops mago
 * with an error that names it (#832). */
static void *engine_framework_function(const char *framework, const char *name)
{
	void *library = dlopen(framework, RTLD_NOW | RTLD_LOCAL);
	void *function = library != NULL ? dlsym(library, name) : NULL;
	if (function == NULL) {
		fprintf(stderr, "mago could not load %s from %s: %s\n", name, framework, dlerror());
		abort();
	}

	return function;
}

static void *engine_loaded(_Atomic(void *) *slot, const char *framework, const char *name)
{
	void *function = atomic_load_explicit(slot, memory_order_acquire);
	if (function == NULL) {
		function = engine_framework_function(framework, name);
		atomic_store_explicit(slot, function, memory_order_release);
	}

	return function;
}

void CFRelease(const void *object)
{
	static _Atomic(void *) release;
	void (*function)(const void *) = (void (*)(const void *)) engine_loaded(
		&release, "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", "CFRelease");
	function(object);
}

const void *SCDynamicStoreCopyProxies(const void *store)
{
	static _Atomic(void *) copy;
	const void *(*function)(const void *) = (const void *(*)(const void *)) engine_loaded(
		&copy, "/System/Library/Frameworks/SystemConfiguration.framework/SystemConfiguration",
		"SCDynamicStoreCopyProxies");

	return function(store);
}
#endif

/* What mago_engine_read reports: a path, or an environment variable with its value, which is NULL when it is unset. */
enum engine_read {
	ENGINE_READ_PATH = 0,
	ENGINE_READ_VARIABLE = 1,
};

enum engine_status {
	ENGINE_DONE = 0,
	ENGINE_THREW = 1,
	ENGINE_BAILED_OUT = 2,
};

extern int mago_engine_answer(zval *arguments, uint32_t count, zval *result);
extern void mago_engine_output(const char *bytes, size_t length);
extern void mago_engine_read(uint8_t kind, const char *name, size_t length, const char *value);
extern const char *mago_engine_variable(const char *name, size_t length);
extern bool mago_engine_variable_at(size_t index, const char **name, const char **value);

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_ask, 0, 0, IS_MIXED, 0)
	ZEND_ARG_VARIADIC_TYPE_INFO(0, arguments, IS_MIXED, 0)
ZEND_END_ARG_INFO()

static ZEND_FUNCTION(ask)
{
	zval *arguments = NULL;
	uint32_t count = 0;
	ZEND_PARSE_PARAMETERS_START(0, -1)
		Z_PARAM_VARIADIC('*', arguments, count)
	ZEND_PARSE_PARAMETERS_END();

	if (mago_engine_answer(arguments, count, return_value) != 0) {
		zend_throw_exception(spl_ce_RuntimeException, Z_STRVAL_P(return_value), 0);
		zval_ptr_dtor(return_value);
		ZVAL_NULL(return_value);
	}
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_cpu_time, 0, 0, IS_LONG, 0)
ZEND_END_ARG_INFO()

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_class_count, 0, 0, IS_LONG, 0)
ZEND_END_ARG_INFO()

/* How many classes, interfaces, traits and enums the interpreter has declared, which grows with each one it declares. */
static ZEND_FUNCTION(cpu_time)
{
	ZEND_PARSE_PARAMETERS_NONE();

	struct timespec used;
	if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &used) != 0) {
		zend_throw_error(NULL, "The thread's processor time could not be read");
		RETURN_THROWS();
	}

	RETURN_LONG((zend_long) used.tv_sec * 1000000000 + used.tv_nsec);
}

static ZEND_FUNCTION(class_count)
{
	ZEND_PARSE_PARAMETERS_NONE();

	RETURN_LONG(zend_hash_num_elements(EG(class_table)));
}

extern zend_string *sharp_compile_code(const char *compiled, size_t length, const char *name, size_t name_length,
	zend_long optimization_level);

/* opcache.optimization_level's default, which the code mago compile writes is optimized to, as opcache optimizes the
 * scripts it caches. */
#define ENGINE_OPTIMIZATION_LEVEL 0x7FFEBFFF

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_compile, 0, 2, IS_STRING, 0)
	ZEND_ARG_TYPE_INFO(0, compiled, IS_STRING, 0)
	ZEND_ARG_TYPE_INFO(0, name, IS_STRING, 0)
ZEND_END_ARG_INFO()

/* The code of the PHP# file called `name` in its project, compiled from `compiled`, the file mago compile wrote with the
 * tree of the file in it, as the engine loads it. */
static ZEND_FUNCTION(compile)
{
	zend_string *compiled, *name, *code;

	ZEND_PARSE_PARAMETERS_START(2, 2)
		Z_PARAM_STR(compiled)
		Z_PARAM_STR(name)
	ZEND_PARSE_PARAMETERS_END();

	code = sharp_compile_code(ZSTR_VAL(compiled), ZSTR_LEN(compiled), ZSTR_VAL(name), ZSTR_LEN(name),
		ENGINE_OPTIMIZATION_LEVEL);
	if (!code) {
		zend_throw_exception_ex(spl_ce_RuntimeException, 0, "%s doesn't compile to the engine's code", ZSTR_VAL(name));
		RETURN_THROWS();
	}
	RETURN_STR(code);
}

static const zend_function_entry engine_functions[] = {
	ZEND_NS_FE("Mago\\Engine", ask, arginfo_ask)
	ZEND_NS_FE("Mago\\Engine", class_count, arginfo_class_count)
	ZEND_NS_FE("Mago\\Engine", cpu_time, arginfo_cpu_time)
	ZEND_NS_FE("Mago\\Engine", compile, arginfo_compile)
	ZEND_FE_END
};

static zend_module_entry engine_module = {
	STANDARD_MODULE_HEADER,
	"mago-engine",
	engine_functions,
	NULL,
	NULL,
	NULL,
	NULL,
	NULL,
	"1",
	STANDARD_MODULE_PROPERTIES
};

static int engine_module_startup(sapi_module_struct *sapi)
{
	return php_module_startup(sapi, &engine_module);
}

static size_t engine_write(const char *bytes, size_t length)
{
	mago_engine_output(bytes, length);
	return length;
}

static void engine_log(const char *message, int syslog_type)
{
	(void) syslog_type;
	mago_engine_output(message, strlen(message));
	mago_engine_output("\n", 1);
}

static void engine_ini_default(HashTable *configuration, const char *name, size_t length, const char *value)
{
	zval setting;
	ZVAL_NEW_STR(&setting, zend_string_init(value, strlen(value), 1));
	zend_hash_str_update(configuration, name, length, &setting);
}

/* The folder of the standard library's code for the engine's build, which lies beside mago's executable. */
static const char *engine_library_code;

static void engine_ini_defaults(HashTable *configuration)
{
	if (engine_library_code) {
		engine_ini_default(configuration, ZEND_STRL("sharp.library_code"), engine_library_code);
	}
	engine_ini_default(configuration, ZEND_STRL("hard_timeout"), "0");
	engine_ini_default(configuration, ZEND_STRL("memory_limit"), "-1");
}

/* getenv() reads the engine's variables before the process's own, and reports each variable it reads from the process's. */
static char *engine_getenv(const char *name, size_t length)
{
	char *variable = (char *) mago_engine_variable(name, length);
	if (variable == NULL) {
		mago_engine_read(ENGINE_READ_VARIABLE, name, length, getenv(name));
	}

	return variable;
}

/* Reports the path a script opened, listed or checked, as an absolute path. */
static void engine_read_path(const char *path)
{
	if (path == NULL || path[0] == '\0') {
		return;
	}

	char absolute[MAXPATHLEN];
	const char *read = path[0] != '/' && expand_filepath(path, absolute) != NULL ? absolute : path;
	mago_engine_read(ENGINE_READ_PATH, read, strlen(read), NULL);
}

static const php_stream_wrapper_ops *engine_plain_files;
static php_stream_wrapper_ops engine_reading_files;

static php_stream *engine_files_open(php_stream_wrapper *wrapper, const char *filename, const char *mode, int options,
	zend_string **opened_path, php_stream_context *context STREAMS_DC)
{
	engine_read_path(filename);
	php_stream *stream = engine_plain_files->stream_opener(wrapper, filename, mode, options, opened_path, context STREAMS_REL_CC);
	if (stream != NULL && opened_path != NULL && *opened_path != NULL) {
		engine_read_path(ZSTR_VAL(*opened_path));
	}

	return stream;
}

static php_stream *engine_files_list(php_stream_wrapper *wrapper, const char *filename, const char *mode, int options,
	zend_string **opened_path, php_stream_context *context STREAMS_DC)
{
	engine_read_path(filename);

	return engine_plain_files->dir_opener(wrapper, filename, mode, options, opened_path, context STREAMS_REL_CC);
}

static int engine_files_stat(php_stream_wrapper *wrapper, const char *url, int flags, php_stream_statbuf *ssb,
	php_stream_context *context)
{
	engine_read_path(url);

	return engine_plain_files->url_stat(wrapper, url, flags, ssb, context);
}

extern void (*php_stat_observer)(zend_string *filename);

/* file_exists(), is_readable(), is_writable() and is_executable() answer a plain path from the file system without the
 * wrapper's url_stat, so php_stat reports each path it checks before it answers. */
static void engine_observe_stat(zend_string *filename)
{
	const char *local = NULL;
	if (ZSTR_LEN(filename) == 0 || zend_str_has_nul_byte(filename)
		|| php_stream_locate_url_wrapper(ZSTR_VAL(filename), &local, 0) != &php_plain_files_wrapper) {
		return;
	}

	engine_read_path(local);
}

/* Every path the plain-files wrapper opens, lists or checks is a read of the script that asks for it. */
static void engine_observe_files(void)
{
	engine_plain_files = php_plain_files_wrapper.wops;
	engine_reading_files = *engine_plain_files;
	engine_reading_files.stream_opener = engine_files_open;
	engine_reading_files.dir_opener = engine_files_list;
	engine_reading_files.url_stat = engine_files_stat;
	php_plain_files_wrapper.wops = &engine_reading_files;
	php_stat_observer = engine_observe_stat;
}

static void (*engine_process_variables)(zval *array);

/* $_ENV and $_SERVER hold the process's environment, then the engine's variables over it. */
static void engine_import_variables(zval *array)
{
	engine_process_variables(array);
	const char *name;
	const char *value;
	for (size_t index = 0; mago_engine_variable_at(index, &name, &value); index++) {
		zval entry;
		ZVAL_STRING(&entry, value);
		zend_hash_str_update(Z_ARRVAL_P(array), name, strlen(name), &entry);
	}
}

static zend_internal_function engine_caller;

/* The frames of the stack the thread's last fatal error stopped, innermost first, each the list of its function's class,
 * empty for a function of no class, and its function's name, which the call that bailed out returns. */
ZEND_TLS zval engine_fatal_frames;

static void engine_forget_fatal_frames(void)
{
	zval_ptr_dtor(&engine_fatal_frames);
	ZVAL_UNDEF(&engine_fatal_frames);
}

/* Keeps the frames of the stack a fatal error stops, before the engine bails out of them. */
static void engine_observe_error(int type, zend_string *file, uint32_t line, zend_string *message)
{
	(void) file;
	(void) line;
	(void) message;
	if (!(type & E_FATAL_ERRORS)) {
		return;
	}
	engine_forget_fatal_frames();
	array_init(&engine_fatal_frames);
	for (zend_execute_data *frame = EG(current_execute_data); frame; frame = frame->prev_execute_data) {
		if (!frame->func || !frame->func->common.function_name) {
			continue;
		}
		zval entry;
		array_init_size(&entry, 2);
		zend_class_entry *scope = frame->func->common.scope;
		add_next_index_str(&entry, scope ? zend_string_copy(scope->name) : ZSTR_EMPTY_ALLOC());
		add_next_index_str(&entry, zend_string_copy(frame->func->common.function_name));
		add_next_index_zval(&engine_fatal_frames, &entry);
	}
}

static int engine_boot(void)
{
	if (php_embed_init(0, NULL) == FAILURE) {
		return -1;
	}

	engine_caller.type = ZEND_INTERNAL_FUNCTION;
	engine_caller.function_name = zend_string_init_interned(ZEND_STRL("Mago\\Engine\\call"), 1);
	zend_observer_error_register(engine_observe_error);
	php_request_shutdown(NULL);
	return 0;
}

#ifdef ENGINE_FREES_AT_EXIT
enum engine_owner_state { ENGINE_STARTING, ENGINE_RUNNING, ENGINE_FAILED, ENGINE_STOPPING };

static pthread_t engine_owner;
static pthread_mutex_t engine_owner_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t engine_owner_changed = PTHREAD_COND_INITIALIZER;
static enum engine_owner_state engine_owner_state = ENGINE_STARTING;

static void engine_owner_set(enum engine_owner_state state)
{
	pthread_mutex_lock(&engine_owner_lock);
	engine_owner_state = state;
	pthread_cond_broadcast(&engine_owner_changed);
	pthread_mutex_unlock(&engine_owner_lock);
}

/* The thread that starts the engine's module is the one that shuts it down, since zend_shutdown destroys the calling
 * thread's persistent list and then every thread's but the starting one's. It starts the module, then waits for the
 * process to end, as the end of php's own command line shuts the module and its SAPI down after the last request. */
static void *engine_own(void *unused)
{
	(void) unused;
	if (engine_boot() != 0) {
		engine_owner_set(ENGINE_FAILED);
		return NULL;
	}

	engine_owner_set(ENGINE_RUNNING);
	pthread_mutex_lock(&engine_owner_lock);
	while (engine_owner_state != ENGINE_STOPPING) {
		pthread_cond_wait(&engine_owner_changed, &engine_owner_lock);
	}
	pthread_mutex_unlock(&engine_owner_lock);

	php_module_shutdown();
	sapi_shutdown();
	tsrm_shutdown();
	return NULL;
}

static void engine_stop(void)
{
	engine_owner_set(ENGINE_STOPPING);
	pthread_join(engine_owner, NULL);
}

static int engine_boot_owned(void)
{
	if (pthread_create(&engine_owner, NULL, engine_own, NULL) != 0) {
		return -1;
	}

	pthread_mutex_lock(&engine_owner_lock);
	while (engine_owner_state == ENGINE_STARTING) {
		pthread_cond_wait(&engine_owner_changed, &engine_owner_lock);
	}
	enum engine_owner_state state = engine_owner_state;
	pthread_mutex_unlock(&engine_owner_lock);
	if (state == ENGINE_FAILED) {
		pthread_join(engine_owner, NULL);
		return -1;
	}

	atexit(engine_stop);
	return 0;
}
#endif

int engine_start(const char *library_code)
{
	engine_library_code = library_code ? strdup(library_code) : NULL;
	php_embed_module.startup = engine_module_startup;
	php_embed_module.ub_write = engine_write;
	php_embed_module.log_message = engine_log;
	php_embed_module.ini_defaults = engine_ini_defaults;
	php_embed_module.php_ini_ignore = 1;
	php_embed_module.getenv = engine_getenv;
	engine_observe_files();
	engine_process_variables = php_import_environment_variables;
	php_import_environment_variables = engine_import_variables;
#ifdef ENGINE_FREES_AT_EXIT
	return engine_boot_owned();
#else
	return engine_boot();
#endif
}

int engine_interpreter_start(void)
{
	ts_resource(0);
	ZEND_TSRMLS_CACHE_UPDATE();
	if (php_request_startup() == FAILURE) {
		return -1;
	}

	SG(headers_sent) = 1;
	SG(request_info).no_headers = 1;
	return 0;
}

/* Sets the PHP setting name to value for the running interpreter's request, as `php -d` sets it, a setting only
 * php.ini may change included. */
int engine_set(const char *name, size_t name_length, const char *value, size_t value_length)
{
	zend_string *setting = zend_string_init(name, name_length, 0);
	zend_result set = zend_alter_ini_entry_chars(setting, value, value_length, ZEND_INI_ALL, ZEND_INI_STAGE_ACTIVATE);
	zend_string_release(setting);

	return set == SUCCESS ? 0 : -1;
}

void engine_interpreter_stop(void)
{
	engine_forget_fatal_frames();
	php_request_shutdown(NULL);
}

void engine_thread_end(void)
{
	if (!tsrm_is_main_thread()) {
		ts_free_thread();
	}
}

/* Writes the exception the engine holds into `result` as the list of its class, message, file and line. */
static void engine_describe_exception(zval *result)
{
	zend_object *exception = EG(exception);
	array_init_size(result, 4);
	add_next_index_str(result, zend_string_copy(exception->ce->name));
	add_next_index_str(result, zval_get_string(
		zend_read_property_ex(exception->ce, exception, ZSTR_KNOWN(ZEND_STR_MESSAGE), 1, &EG(uninitialized_zval))));
	add_next_index_str(result, zval_get_string(
		zend_read_property_ex(exception->ce, exception, ZSTR_KNOWN(ZEND_STR_FILE), 1, &EG(uninitialized_zval))));
	add_next_index_long(result, zval_get_long(
		zend_read_property_ex(exception->ce, exception, ZSTR_KNOWN(ZEND_STR_LINE), 1, &EG(uninitialized_zval))));
	zend_clear_exception();
}

int engine_run_script(const char *path, zval *result)
{
	/* zend_catch returns here through longjmp, so status lives in memory, where the assignments before it stay. */
	volatile int status = ENGINE_DONE;
	ZVAL_NULL(result);
	zend_try {
		zend_file_handle handle;
		zend_stream_init_filename(&handle, path);
		zend_op_array *script = zend_compile_file(&handle, ZEND_REQUIRE);
		zend_destroy_file_handle(&handle);
		if (script == NULL) {
			status = EG(exception) ? ENGINE_THREW : ENGINE_BAILED_OUT;
		} else {
			zval returned;
			ZVAL_UNDEF(&returned);
			zend_execute(script, &returned);
			zend_destroy_static_vars(script);
			destroy_op_array(script);
			efree_size(script, sizeof(zend_op_array));
			zval_ptr_dtor(&returned);
			if (EG(exception)) {
				status = ENGINE_THREW;
			}
		}
		if (status == ENGINE_THREW) {
			engine_describe_exception(result);
		}
	} zend_catch {
		status = ENGINE_BAILED_OUT;
	} zend_end_try();
	return status;
}

int engine_call(const char *function, size_t length, zval *arguments, uint32_t count, zval *result)
{
	/* zend_catch returns here through longjmp, so status lives in memory, where the assignments before it stay. */
	volatile int status = ENGINE_DONE;
	ZVAL_NULL(result);
	engine_forget_fatal_frames();
	zend_execute_data caller = {0};
	caller.func = (zend_function *) &engine_caller;
	EG(current_execute_data) = &caller;
	zend_try {
		zval name;
		ZVAL_STRINGL(&name, function, length);
		if (call_user_function(NULL, NULL, &name, result, count, arguments) == FAILURE) {
			status = ENGINE_BAILED_OUT;
		} else if (EG(exception)) {
			zval_ptr_dtor(result);
			engine_describe_exception(result);
			status = ENGINE_THREW;
		}
		zval_ptr_dtor(&name);
	} zend_catch {
		status = ENGINE_BAILED_OUT;
		/* A call that bails out returns the frames its fatal error stopped. */
		if (Z_TYPE(engine_fatal_frames) == IS_ARRAY) {
			ZVAL_COPY_VALUE(result, &engine_fatal_frames);
			ZVAL_UNDEF(&engine_fatal_frames);
		}
	} zend_end_try();
	EG(current_execute_data) = NULL;
	return status;
}

zend_executor_globals *engine_executor_globals(void)
{
	return (zend_executor_globals *) ((char *) &EG(vm_interrupt) - offsetof(zend_executor_globals, vm_interrupt));
}

void engine_interrupt(zend_executor_globals *globals)
{
	zend_atomic_bool_store(&globals->timed_out, true);
	zend_atomic_bool_store(&globals->vm_interrupt, true);
}

void engine_clear_interrupt(zend_executor_globals *globals)
{
	zend_atomic_bool_store(&globals->timed_out, false);
	zend_atomic_bool_store(&globals->vm_interrupt, false);
}

void engine_value_null(zval *value)
{
	ZVAL_NULL(value);
}

void engine_value_bool(zval *value, bool flag)
{
	ZVAL_BOOL(value, flag);
}

void engine_value_int(zval *value, int64_t number)
{
	ZVAL_LONG(value, number);
}

void engine_value_float(zval *value, double number)
{
	ZVAL_DOUBLE(value, number);
}

void engine_value_string(zval *value, const char *bytes, size_t length)
{
	ZVAL_STRINGL_FAST(value, bytes, length);
}

void engine_value_array(zval *value, uint32_t size)
{
	array_init_size(value, size);
}

zval *engine_array_push(zval *array)
{
	zval slot;
	ZVAL_NULL(&slot);
	return zend_hash_next_index_insert(Z_ARRVAL_P(array), &slot);
}

zval *engine_array_insert(zval *array, const char *key, size_t length)
{
	zval slot;
	ZVAL_NULL(&slot);
	return zend_symtable_str_update(Z_ARRVAL_P(array), key, length, &slot);
}

/* The class `name`, loaded by the interpreter's autoloaders when no file declared it yet, as the analysis SDK's classes
 * load from the project's autoloader, or NULL. */
static zend_class_entry *engine_class(const char *name, size_t length)
{
	zend_string *class_name = zend_string_init(name, length, 0);
	zend_class_entry *class = zend_lookup_class(class_name);
	zend_string_release(class_name);
	if (EG(exception)) {
		zend_clear_exception();
		return NULL;
	}

	return class;
}

/* Writes an object of the class `name` into `value`, with no constructor run, and returns whether one loads that can
 * be built. The caller sets each of its properties next, which builds a PHP# object as its constructor would. */
bool engine_value_object(zval *value, const char *name, size_t length)
{
	zend_class_entry *class = engine_class(name, length);
	if (class == NULL
		|| (class->ce_flags
			& (ZEND_ACC_INTERFACE | ZEND_ACC_TRAIT | ZEND_ACC_ENUM | ZEND_ACC_IMPLICIT_ABSTRACT_CLASS
				| ZEND_ACC_EXPLICIT_ABSTRACT_CLASS))
			!= 0) {
		return false;
	}

	if (object_init_to_build(value, class) != SUCCESS) {
		zend_clear_exception();
		return false;
	}

	return true;
}

/* Whether a property of `type` takes `value` as it is, with no conversion: a value of a type it names, or an object of a
 * class it names or of a class below one. It throws nothing, since no PHP runs while Mago writes a call's values. */
static bool engine_type_takes(const zend_type *type, const zval *value)
{
	if (ZEND_TYPE_CONTAINS_CODE(*type, Z_TYPE_P(value))) {
		return true;
	}

	if (Z_TYPE_P(value) != IS_OBJECT || !ZEND_TYPE_IS_COMPLEX(*type)) {
		return false;
	}

	const zend_type *single;
	ZEND_TYPE_FOREACH(*type, single) {
		if (ZEND_TYPE_HAS_NAME(*single)) {
			zend_class_entry *named = zend_lookup_class_ex(ZEND_TYPE_NAME(*single), NULL, ZEND_FETCH_CLASS_NO_AUTOLOAD);
			if (named != NULL && instanceof_function(Z_OBJCE_P(value), named)) {
				return true;
			}
		}
	} ZEND_TYPE_FOREACH_END();

	return false;
}

/* Sets the property `name` that the class of `object` declares to `property`, which it takes, once, and returns
 * whether the class declares it unset, as an instance property whose type takes the value with no conversion. */
/* Spec section 30's Map of `entries`, which the engine's PHP# extension builds; php_sharp.h declares it. */
ZEND_API zend_object *sharp_map_of(HashTable *entries, zend_string *type_arguments);

/* Replaces the array `value` holds by the Map of its entries when `type` takes a Map and no array, as a PHP# property
 * typed `Map<K, V>` does: mago writes a map as an array, the one shape a plain PHP property takes. */
static void engine_map_for(const zend_type *type, zval *value)
{
	if (Z_TYPE_P(value) != IS_ARRAY || !ZEND_TYPE_IS_SET(*type) || ZEND_TYPE_CONTAINS_CODE(*type, IS_ARRAY)) {
		return;
	}
	zend_string *map = ZSTR_INIT_LITERAL("Sharp\\Map", 0);
	bool takes_map = false;
	const zend_type *single;
	ZEND_TYPE_FOREACH(*type, single) {
		takes_map = takes_map || (ZEND_TYPE_HAS_NAME(*single) && zend_string_equals_ci(ZEND_TYPE_NAME(*single), map));
	} ZEND_TYPE_FOREACH_END();
	zend_string_release(map);
	if (!takes_map) {
		return;
	}
	zend_object *built = sharp_map_of(Z_ARRVAL_P(value), NULL);
	if (built == NULL) {
		zend_clear_exception();
		return;
	}
	zval_ptr_dtor(value);
	ZVAL_OBJ(value, built);
}

bool engine_object_set(zval *object, const char *name, size_t length, zval *property)
{
	zend_object *built = Z_OBJ_P(object);
	zend_property_info *info = zend_hash_str_find_ptr(&built->ce->properties_info, name, length);
	if (info == NULL || (info->flags & ZEND_ACC_STATIC) != 0) {
		zval_ptr_dtor(property);
		return false;
	}

	zval *slot = OBJ_PROP(built, info->offset);
	engine_map_for(&info->type, property);
	if (Z_TYPE_P(slot) != IS_UNDEF || (ZEND_TYPE_IS_SET(info->type) && !engine_type_takes(&info->type, property))) {
		zval_ptr_dtor(property);
		return false;
	}

	ZVAL_COPY_VALUE(slot, property);
	Z_PROP_FLAG_P(slot) &= ~(IS_PROP_UNINIT | IS_PROP_REINITABLE);
	return true;
}

/* The name of an instance property the class of `object` stores that is still unset, or NULL when each one is set. A
 * virtual property, as PHP#'s `length => end - start`, stores nothing. */
const char *engine_object_unset(const zval *object, size_t *length)
{
	zend_object *built = Z_OBJ_P(object);
	zend_property_info *info;
	ZEND_HASH_MAP_FOREACH_PTR(&built->ce->properties_info, info) {
		if ((info->flags & (ZEND_ACC_STATIC | ZEND_ACC_VIRTUAL)) == 0
			&& Z_TYPE_P(OBJ_PROP(built, info->offset)) == IS_UNDEF) {
			const char *class = NULL;
			const char *unmangled = NULL;
			zend_unmangle_property_name_ex(info->name, &class, &unmangled, length);
			return unmangled;
		}
	} ZEND_HASH_FOREACH_END();

	return NULL;
}

/* Writes the case `name` of the enum `enumeration` into `value`, and returns whether the enum loads and has that case. */
bool engine_value_case(zval *value, const char *enumeration, size_t length, const char *name, size_t name_length)
{
	zend_class_entry *class = engine_class(enumeration, length);
	if (class == NULL || (class->ce_flags & ZEND_ACC_ENUM) == 0) {
		return false;
	}

	zend_class_constant *constant = zend_hash_str_find_ptr(CE_CONSTANTS_TABLE(class), name, name_length);
	if (constant == NULL || (ZEND_CLASS_CONST_FLAGS(constant) & ZEND_CLASS_CONST_IS_CASE) == 0) {
		return false;
	}

	if (Z_TYPE(constant->value) == IS_CONSTANT_AST && zval_update_constant_ex(&constant->value, constant->ce) != SUCCESS) {
		zend_clear_exception();
		return false;
	}

	ZVAL_OBJ_COPY(value, Z_OBJ(constant->value));
	return true;
}

/* Writes `written`, a value written before, into `value` as the same engine value, by its refcount: one object, array
 * or string in both places, as every place of an enum's case holds one object. */
void engine_value_copy(zval *value, const zval *written)
{
	ZVAL_COPY(value, written);
}

void engine_value_release(zval *value)
{
	zval_ptr_dtor(value);
}

uint8_t engine_value_type(const zval *value)
{
	return Z_TYPE_P(value) == IS_REFERENCE ? Z_TYPE_P(Z_REFVAL_P(value)) : Z_TYPE_P(value);
}

static const zval *engine_dereference(const zval *value)
{
	return Z_TYPE_P(value) == IS_REFERENCE ? Z_REFVAL_P(value) : value;
}

int64_t engine_value_long(const zval *value)
{
	return Z_LVAL_P(engine_dereference(value));
}

double engine_value_double(const zval *value)
{
	return Z_DVAL_P(engine_dereference(value));
}

const char *engine_value_bytes(const zval *value, size_t *length)
{
	const zval *string = engine_dereference(value);
	*length = Z_STRLEN_P(string);
	return Z_STRVAL_P(string);
}

bool engine_array_is_list(const zval *value)
{
	return zend_array_is_list(Z_ARRVAL_P(engine_dereference(value)));
}

uint32_t engine_array_count(const zval *value)
{
	return zend_hash_num_elements(Z_ARRVAL_P(engine_dereference(value)));
}

bool engine_array_entry(
	const zval *array, uint32_t *position, const zval **value, const char **key, size_t *key_length, int64_t *index)
{
	HashTable *table = Z_ARRVAL_P(engine_dereference(array));
	HashPosition cursor = *position;
	zval *entry = zend_hash_get_current_data_ex(table, &cursor);
	if (entry == NULL) {
		return false;
	}

	zend_string *string_key = NULL;
	zend_ulong number_key = 0;
	zend_hash_get_current_key_ex(table, &string_key, &number_key, &cursor);
	*value = entry;
	*key = string_key == NULL ? NULL : ZSTR_VAL(string_key);
	*key_length = string_key == NULL ? 0 : ZSTR_LEN(string_key);
	*index = (int64_t) number_key;
	zend_hash_move_forward_ex(table, &cursor);
	*position = cursor;
	return true;
}
