/* php-http's SAPI: the embed SAPI with the callbacks of FrankenPHP's worker mode in its place, each named after the
 * frankenphp.c function it copies, so the engine runs a PHP# app's front controller once per HTTP request inside one
 * PHP request each worker thread keeps open. The Rust server, src/main.rs, hands each request's fields to
 * http_handle as its connection's buffer holds them, and writes the response the request flushes and leaves. */
#include <php.h>
#include <SAPI.h>
#include <Zend/zend_closures.h>
#include <Zend/zend_enum.h>
#include <Zend/zend_exceptions.h>
#include <Zend/zend_ini.h>
#include <Zend/zend_smart_str.h>
#include <Zend/zend_system_id.h>
#include <ext/json/php_json.h>
#include <ext/opcache/zend_accelerator_api.h>
#include <ext/random/php_random.h>
#include <ext/standard/basic_functions.h>
#include <ext/standard/head.h>
#include <php_main.h>
#include <php_output.h>
#include <php_variables.h>
#include <rfc1867.h>
#include <pthread.h>
#include <sapi/embed/php_embed.h>
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
/* The engine's own header, from the source tree, which build.rs adds: make installs no header of ext/sharp. */
#include "php_sharp.h"

/* A byte range of the Rust server's request, which it keeps for the request's run. */
typedef struct {
  const char *ptr;
  size_t len;
} http_bytes;

/* One header field, as the request's head holds it. */
typedef struct {
  http_bytes name;
  http_bytes value;
} http_field;

typedef struct {
  const char *method;
  /* "http", or "https" on a TLS connection. */
  const char *scheme;
  http_bytes request_uri;
  http_bytes query_string;
  http_bytes host;
  const char *server_protocol;
  const char *remote_addr;
  const char *remote_port;
  /* The port of the listener that accepted the connection. */
  const char *server_port;
  size_t field_count;
  const http_field *fields;
  /* The Content-Type field, empty when the request has none, and the body the server collected whole. */
  http_bytes content_type;
  http_bytes body;
} http_request;

typedef struct {
  int status;
  const char *headers;
  size_t headers_len;
  const char *body;
  size_t body_len;
} http_response;

static __thread const http_request *current_request;
/* How many bytes of the request's body http_read_post gave so far. */
static __thread size_t body_read;
static __thread smart_str response_headers;
static __thread smart_str response_body;
static __thread int response_status;
static __thread int server_context;
static __thread zend_string *front_class;

/* The classes each request's front controller runs on, which open_request resolves once its build has run, so no
 * request looks a class up: the front class, and the Sharp.Net types of the request's HttpContext. Each is
 * NULL in a worker whose start failed. */
static __thread struct {
  zend_class_entry *front, *method, *request, *server_response, *writer, *context, *form_file, *bad_request;
  /* The type arguments of the Maps request_of builds, which the process keeps, so no request parses their text. */
  const sharp_type *headers_type, *form_type, *fields_type;
} kept;

/* The front controller and the project's autoloader, which every worker loads once. */
static char *script_filename;
static char *script_name;
static char *autoload;
/* The project's .sharp folder, the one autoload is in. */
static char *compiled_folder;

static struct {
  zend_string *request_method, *request_uri, *query_string, *server_protocol, *remote_addr, *remote_port,
      *server_port, *server_name, *script_filename, *script_name, *server_software, *php_http, *auth_type;
} strings;

/* frankenphp_init_persistent_string */
static zend_string *persistent_string(const char *string, size_t len) {
  zend_string *z_string = zend_string_init(string, len, 1);
  zend_string_hash_val(z_string);
  GC_ADD_FLAGS(z_string, IS_STR_INTERNED);
  return z_string;
}

static void init_strings(void) {
#define S(name, str) strings.name = persistent_string(str, sizeof(str) - 1)
  S(request_method, "REQUEST_METHOD");
  S(request_uri, "REQUEST_URI");
  S(query_string, "QUERY_STRING");
  S(server_protocol, "SERVER_PROTOCOL");
  S(remote_addr, "REMOTE_ADDR");
  S(remote_port, "REMOTE_PORT");
  S(server_port, "SERVER_PORT");
  S(server_name, "SERVER_NAME");
  S(script_filename, "SCRIPT_FILENAME");
  S(script_name, "SCRIPT_NAME");
  S(server_software, "SERVER_SOFTWARE");
  S(php_http, "php-http");
  S(auth_type, "AUTH_TYPE");
#undef S
}

/* main.rs's write of a flush: the response's head on the first, then what the request wrote since as one chunk. True
 * once a write found the client gone. */
extern bool http_connection_flush(int status, const char *headers, size_t headers_len, const char *body,
                                  size_t body_len);
/* main.rs's end of a response before its request ends: the head unless a flush sent it, what the request wrote since
 * its last flush, and the body's end. */
extern void http_connection_finish(int status, const char *headers, size_t headers_len, const char *body,
                                   size_t body_len);
/* main.rs's count of a request against a rate-limit key, in the process every worker thread shares: 0 when the request
 * is counted, else the milliseconds until the key's window ends. */
extern uint64_t http_rate_limit(const unsigned char *key, size_t key_length, uint64_t permits, uint64_t permit_count,
                                uint64_t window_ms);
extern void http_rate_limit_reset(const unsigned char *key, size_t key_length);
/* Whether the request flushed, so its response started before it ended. */
static __thread bool response_flushed;
/* Whether the request ended its response with fastcgi_finish_request(), after which what it writes goes nowhere. */
static __thread bool response_finished;

static void answer_throw(void);

/* Sends the response's head, once. PHP sends a head before the first byte a request prints, and a print here is no
 * response, so a request runs with no_headers set, which holds PHP's send back, until its response sends its head
 * through this: writeResponse, flush, fastcgi_finish_request and the request's end. A thread that runs no request keeps
 * the flag as it set it, and PHP's own rules of its head. */
static void send_head(void) {
  if (current_request) {
    SG(request_info).no_headers = 0;
  }
  php_header();
}

/* Sends what the request wrote since its last flush to its connection, and empties the buffer. Once the client is
 * gone, the request learns it as PHP's own servers tell it: connection_aborted() reads 1, and the request stops here,
 * unless it called ignore_user_abort(true). It stops as a `timeout` stops a call, where PHP's servers jump out of it, so
 * its `finally` blocks run. It stops once: a write of those blocks goes nowhere. */
static void flush_to_connection(void) {
  if (!current_request || response_finished) {
    return;
  }
  smart_str_0(&response_headers);
  bool gone = http_connection_flush(
      response_status, response_headers.s ? ZSTR_VAL(response_headers.s) : "",
      response_headers.s ? ZSTR_LEN(response_headers.s) : 0, response_body.s ? ZSTR_VAL(response_body.s) : "",
      response_body.s ? ZSTR_LEN(response_body.s) : 0);
  if (response_body.s) {
    ZSTR_LEN(response_body.s) = 0;
  }
  response_flushed = true;
  if (gone && !(PG(connection_status) & PHP_CONNECTION_ABORTED)) {
    PG(connection_status) = PHP_CONNECTION_ABORTED;
    php_output_set_status(PHP_OUTPUT_DISABLED);
    if (!PG(ignore_user_abort)) {
      sharp_stop_program();
    }
  }
}

/* What PHP prints goes to the server's log, stderr, never a response: spec section 27, the response is written only
 * through the HttpContext's response, Sharp\Internal\writeResponse. */
static size_t http_ub_write(const char *str, size_t str_length) {
  fwrite(str, 1, str_length, stderr);
  return str_length;
}

static void append_header(sapi_header_struct *h) {
  smart_str_appendl_ex(&response_headers, h->header, h->header_len, true);
  smart_str_appendc_ex(&response_headers, '\n', true);
}

/* frankenphp_send_headers: the status http_response_code() set, and each header header(), header_remove() and
 * setcookie() left. */
static int http_send_headers(sapi_headers_struct *sapi_headers) {
  response_status = SG(sapi_headers).http_response_code ? SG(sapi_headers).http_response_code : 200;
  zend_llist_apply(&sapi_headers->headers, (llist_apply_func_t)append_header);
  return SAPI_HEADER_SENT_SUCCESSFULLY;
}

/* frankenphp_sapi_flush: PHP's flush() sends the response's head and what the request wrote so far. */
static void http_sapi_flush(void *context) {
  (void)context;
  send_head();
  flush_to_connection();
}

/* fastcgi_finish_request(), as FPM's fpm_main.c defines it: the request's output buffers end and its head is sent, then
 * its response ends with what it wrote, so the client has it whole while the request runs on. True the first time, and
 * false once the response ended. */
static ZEND_FUNCTION(fastcgi_finish_request) {
  ZEND_PARSE_PARAMETERS_NONE();
  if (response_finished || !current_request) {
    RETURN_FALSE;
  }
  php_output_end_all();
  send_head();
  answer_throw();
  smart_str_0(&response_headers);
  http_connection_finish(response_status, response_headers.s ? ZSTR_VAL(response_headers.s) : "",
                         response_headers.s ? ZSTR_LEN(response_headers.s) : 0,
                         response_body.s ? ZSTR_VAL(response_body.s) : "", response_body.s ? ZSTR_LEN(response_body.s) : 0);
  if (response_body.s) {
    ZSTR_LEN(response_body.s) = 0;
  }
  response_finished = true;
  RETURN_TRUE;
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_fastcgi_finish_request, 0, 0, _IS_BOOL, 0)
ZEND_END_ARG_INFO()

/* Sharp\Internal\writeResponse, which SystemHttpResponseFeature.write calls: `text` joins the response's body, the cork buffer,
 * after the response's head is sent, as PHP sends it before its first output, and the buffer goes out once it holds
 * more than 16 KiB, as frankenphp_ub_write sends it. The response's buffers are persistent, since a request that ends
 * early ends the worker's PHP request, which frees the request's memory, before the server writes them out. A finished
 * response takes no more. */
static ZEND_FUNCTION(writeResponse) {
  zend_string *text;
  ZEND_PARSE_PARAMETERS_START(1, 1)
  Z_PARAM_STR(text)
  ZEND_PARSE_PARAMETERS_END();
  (void)return_value;
  if (response_finished || !current_request) {
    return;
  }
  send_head();
  smart_str_appendl_ex(&response_body, ZSTR_VAL(text), ZSTR_LEN(text), true);
  if (ZSTR_LEN(response_body.s) > 16 * 1024) {
    flush_to_connection();
  }
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_writeResponse, 0, 1, IS_VOID, 0)
ZEND_ARG_TYPE_INFO(0, text, IS_STRING, 0)
ZEND_END_ARG_INFO()

/* Sharp\Internal\rateLimit, which SystemRateLimits.take calls: spends `permitCount` of `key`'s `permits` in a window of
 * `windowMilliseconds`, in main.rs's process-wide map, and gives 0 when the window has them, else the milliseconds until
 * the key's window ends. A `permitCount` of 0 spends nothing. */
static ZEND_FUNCTION(rateLimit) {
  zend_string *key;
  zend_long permits, permit_count, window_milliseconds;
  ZEND_PARSE_PARAMETERS_START(4, 4)
  Z_PARAM_STR(key)
  Z_PARAM_LONG(permits)
  Z_PARAM_LONG(permit_count)
  Z_PARAM_LONG(window_milliseconds)
  ZEND_PARSE_PARAMETERS_END();
  RETURN_LONG((zend_long)http_rate_limit((const unsigned char *)ZSTR_VAL(key), ZSTR_LEN(key),
                                         (uint64_t)(permits < 0 ? 0 : permits),
                                         (uint64_t)(permit_count < 0 ? 0 : permit_count),
                                         (uint64_t)(window_milliseconds < 0 ? 0 : window_milliseconds)));
}

/* Sharp\Internal\rateLimitReset, which SystemRateLimits.reset calls: forgets `key`'s window in main.rs's process-wide
 * map, so its next request starts a new one with every permit. */
static ZEND_FUNCTION(rateLimitReset) {
  zend_string *key;
  ZEND_PARSE_PARAMETERS_START(1, 1)
  Z_PARAM_STR(key)
  ZEND_PARSE_PARAMETERS_END();
  http_rate_limit_reset((const unsigned char *)ZSTR_VAL(key), ZSTR_LEN(key));
  RETURN_NULL();
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_rateLimitReset, 0, 1, IS_VOID, 0)
ZEND_ARG_TYPE_INFO(0, key, IS_STRING, 0)
ZEND_END_ARG_INFO()

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_rateLimit, 0, 4, IS_LONG, 0)
ZEND_ARG_TYPE_INFO(0, key, IS_STRING, 0)
ZEND_ARG_TYPE_INFO(0, permits, IS_LONG, 0)
ZEND_ARG_TYPE_INFO(0, permitCount, IS_LONG, 0)
ZEND_ARG_TYPE_INFO(0, windowMilliseconds, IS_LONG, 0)
ZEND_END_ARG_INFO()

/* sapi/http/src/main.rs and tests.rs */
extern const char *http_wait_for_build(size_t *length);
extern bool http_test_job(uint8_t job[16]);
extern void http_copy_process(void);

/* Spec section 35: the process that runs a project's tests starts while `sharp test` still builds the project, and waits
 * here until it is built. Returns the list of the tests to run. */
static ZEND_FUNCTION(waitForBuild) {
  ZEND_PARSE_PARAMETERS_NONE();
  size_t length = 0;
  const char *tests = http_wait_for_build(&length);
  if (tests) {
    RETURN_STRINGL(tests, length);
  }
  RETURN_EMPTY_STRING();
}

/* Reads the file `file` into opcache's memory, from where a later include takes it. A file read so is not included, where
 * opcache_compile_file() leaves include_once to skip it. */
static ZEND_FUNCTION(readAhead) {
  (void)return_value;
  zend_string *file;
  ZEND_PARSE_PARAMETERS_START(1, 1)
  Z_PARAM_PATH_STR(file)
  ZEND_PARSE_PARAMETERS_END();
  zend_function *compile = zend_hash_str_find_ptr(EG(function_table), ZEND_STRL("opcache_compile_file"));
  if (!compile) {
    return;
  }
  HashTable *included = &EG(included_files);
  uint32_t before = included->nNumUsed;
  zval argument, compiled;
  ZVAL_STR(&argument, file);
  zend_call_known_function(compile, NULL, NULL, &compiled, 1, &argument, NULL);
  zval_ptr_dtor(&compiled);
  while (included->nNumUsed > before) {
    zend_hash_del_bucket(included, &included->arData[included->nNumUsed - 1]);
  }
}

/* Spec section 35: the process that `sharp test` copies for each process that runs its tests goes on in the copies
 * alone. */
static ZEND_FUNCTION(copyProcess) {
  (void)return_value;
  ZEND_PARSE_PARAMETERS_NONE();
  http_copy_process();
}

/* The next job of a test process, as the four numbers `sharp test` wrote, or null once every test ran. */
static ZEND_FUNCTION(testJob) {
  ZEND_PARSE_PARAMETERS_NONE();
  uint32_t job[4];
  if (!http_test_job((uint8_t *)job)) {
    RETURN_NULL();
  }
  array_init_size(return_value, 4);
  for (size_t i = 0; i < 4; i++) {
    add_next_index_long(return_value, job[i]);
  }
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_waitForBuild, 0, 0, IS_STRING, 0)
ZEND_END_ARG_INFO()

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_readAhead, 0, 1, IS_VOID, 0)
ZEND_ARG_TYPE_INFO(0, file, IS_STRING, 0)
ZEND_END_ARG_INFO()

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_copyProcess, 0, 0, IS_VOID, 0)
ZEND_END_ARG_INFO()

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_testJob, 0, 0, IS_ARRAY, 1)
ZEND_END_ARG_INFO()

/* The functions php-http gives every request, beside the engine's. */
static const zend_function_entry http_functions[] = {
    ZEND_FE(fastcgi_finish_request, arginfo_fastcgi_finish_request)
        ZEND_NS_FE("Sharp\\Internal", writeResponse, arginfo_writeResponse)
            ZEND_NS_FE("Sharp\\Internal", rateLimit, arginfo_rateLimit)
                ZEND_NS_FE("Sharp\\Internal", rateLimitReset, arginfo_rateLimitReset)
                    ZEND_NS_FE("Sharp\\Internal", readAhead, arginfo_readAhead)
                    ZEND_NS_FE("Sharp\\Internal", waitForBuild, arginfo_waitForBuild)
                    ZEND_NS_FE("Sharp\\Internal", copyProcess, arginfo_copyProcess)
                        ZEND_NS_FE("Sharp\\Internal", testJob, arginfo_testJob) ZEND_FE_END};

/* A user opcode handler on each ZEND_FETCH_* opcode: a fetch of an auto global by its name builds it first while it is
 * armed, as zend_is_auto_global does when it compiles code that names it, since code compiled once runs every
 * request. */
static int fetch_auto_global(zend_execute_data *execute_data) {
  const zend_op *opline = EX(opline);
  if ((opline->extended_value & ZEND_FETCH_TYPE_MASK) == ZEND_FETCH_GLOBAL && opline->op1_type == IS_CONST) {
    zend_auto_global *auto_global = zend_hash_find_ptr(CG(auto_globals), Z_STR_P(RT_CONSTANT(opline, opline->op1)));
    if (auto_global != NULL && auto_global->armed) {
      auto_global->armed = auto_global->auto_global_callback(auto_global->name);
    }
  }
  return ZEND_USER_OPCODE_DISPATCH;
}

/* opcache saves a script with the handler its opcodes have, so `run` and the server, which share a file cache folder, both
 * put the fetch handler on. It goes on after the engine started, since opcache turns its JIT off when it starts with a user
 * opcode handler in place. The entropy names the folder, so one whose scripts were saved without the handler is not read. */
static PHP_MINIT_FUNCTION(http) {
  (void)type;
  (void)module_number;
  return zend_add_system_entropy("php-http", "fetch_auto_global", ZEND_STRL("fetch_auto_global"));
}

/* After php_embed_init and before the first script runs, in `run` as in the server: the fetch handler on every opcode that
 * reads or writes a variable by name. */
void http_fetch_init(void) {
  const uint8_t fetches[] = {ZEND_FETCH_R, ZEND_FETCH_W, ZEND_FETCH_RW, ZEND_FETCH_IS, ZEND_FETCH_UNSET, ZEND_FETCH_FUNC_ARG};
  for (size_t i = 0; i < sizeof(fetches); i++) {
    zend_set_user_opcode_handler(fetches[i], fetch_auto_global);
  }
}

/* A request that ends its worker's PHP request sends its head as PHP's shutdown reaches its modules, after its shutdown
 * functions and output buffers. */
static PHP_RSHUTDOWN_FUNCTION(http) {
  (void)type;
  (void)module_number;
  if (current_request) {
    send_head();
  }
  return SUCCESS;
}

/* php-http's module, which carries its functions, as FPM's cgi_module_entry carries fastcgi_finish_request. */
static zend_module_entry http_module = {
    STANDARD_MODULE_HEADER, "php-http", http_functions, PHP_MINIT(http), NULL, NULL, PHP_RSHUTDOWN(http), NULL, PHP_VERSION,
    STANDARD_MODULE_PROPERTIES};

/* The extensions the build's extensions.json lists, which http_extensions sets before the engine starts. */
static const char *const *http_extension_names = NULL;
static size_t http_extension_count = 0;

void http_extensions(const char *const *names, size_t count) {
  http_extension_names = names;
  http_extension_count = count;
}

static bool http_extension_file(const char *name, char *path, size_t size) {
  int length = snprintf(path, size, "%s/%s.so", PHP_EXTENSION_DIR, name);
  return length > 0 && (size_t)length < size && access(path, R_OK) == 0;
}

static bool http_extension_listed(char **lines, size_t lines_count, const char *name) {
  for (size_t index = 0; index < lines_count; index++) {
    if (strcmp(lines[index], name) == 0) return true;
  }
  return false;
}

/* Adds `name` to `lines` after each extension it requires, as ld orders a library after its DT_NEEDED: the required
 * modules `name`'s own .so lists, read from its get_module() entry, that are .so files of the extension folder too. */
static void http_extension_add(char **lines, size_t *lines_count, size_t capacity, const char *name) {
  char path[PATH_MAX];
  if (http_extension_listed(lines, *lines_count, name) || !http_extension_file(name, path, sizeof(path))) return;
  void *library = dlopen(path, RTLD_LAZY | RTLD_LOCAL);
  if (library == NULL) {
    fprintf(stderr, "php-http: %s: %s\n", path, dlerror());
    return;
  }
  zend_module_entry *(*get_module)(void) = (zend_module_entry * (*)(void)) dlsym(library, "get_module");
  const zend_module_dep *dependency = get_module == NULL ? NULL : get_module()->deps;
  for (; dependency != NULL && dependency->name != NULL; dependency++) {
    if (dependency->type == MODULE_DEP_REQUIRED) http_extension_add(lines, lines_count, capacity, dependency->name);
  }
  dlclose(library);
  if (*lines_count < capacity && !http_extension_listed(lines, *lines_count, name)) lines[(*lines_count)++] = strdup(name);
}

/* The embed SAPI's startup, with php-http's module beside the engine's, as FPM's php_cgi_startup starts with its own.
 * The extensions the build lists load through the module's ini entries, each as an `extension=<name>.so` line, as an ini
 * file of conf.d loads them. */
static int http_startup(sapi_module_struct *module) {
  size_t capacity = http_extension_count * 4 + 1;
  char **lines = calloc(capacity, sizeof(char *));
  size_t lines_count = 0;
  for (size_t index = 0; index < http_extension_count; index++) {
    http_extension_add(lines, &lines_count, capacity, http_extension_names[index]);
  }
  size_t base = strlen(module->ini_entries);
  size_t size = base + 1;
  for (size_t index = 0; index < lines_count; index++) size += strlen("extension=.so\n") + strlen(lines[index]);
  char *entries = malloc(size);
  memcpy(entries, module->ini_entries, base);
  char *end = entries + base;
  for (size_t index = 0; index < lines_count; index++) {
    end += sprintf(end, "extension=%s.so\n", lines[index]);
    free(lines[index]);
  }
  *end = '\0';
  free(lines);
  module->ini_entries = entries;

  return php_module_startup(module, &http_module);
}

/* The cookie string waits for the first superglobal built: see build_request_strings. */
static char *http_read_cookies(void) { return NULL; }

/* frankenphp_read_post: the next bytes of the request's body, from where the last read ended, which the engine's form
 * and multipart readers, php://input and request_parse_body() all read through. */
static size_t http_read_post(char *buffer, size_t count) {
  const http_request *r = current_request;
  if (r == NULL || body_read >= r->body.len) {
    return 0;
  }
  size_t length = MIN(count, r->body.len - body_read);
  memcpy(buffer, r->body.ptr + body_read, length);
  body_read += length;
  return length;
}

static __thread bool request_strings_built;

/* On the first superglobal built this request: SG(request_info).query_string, which $_GET parses, and
 * SG(request_info).cookie_data, which $_COOKIE parses, the Cookie fields joined by "; ". */
static void build_request_strings(void) {
  const http_request *r = current_request;
  if (request_strings_built || r == NULL) {
    return;
  }
  request_strings_built = true;
  SG(request_info).query_string = estrndup(r->query_string.ptr, r->query_string.len);
  size_t length = 0;
  for (size_t i = 0; i < r->field_count; i++) {
    const http_field *f = &r->fields[i];
    if (f->name.len == 6 && strncasecmp(f->name.ptr, "cookie", 6) == 0) {
      length += (length ? 2 : 0) + f->value.len;
    }
  }
  if (length == 0) {
    return;
  }
  char *cookies = malloc(length + 1), *end = cookies;
  for (size_t i = 0; i < r->field_count; i++) {
    const http_field *f = &r->fields[i];
    if (f->name.len == 6 && strncasecmp(f->name.ptr, "cookie", 6) == 0) {
      if (end != cookies) {
        memcpy(end, "; ", 2);
        end += 2;
      }
      memcpy(end, f->value.ptr, f->value.len);
      end += f->value.len;
    }
  }
  *end = '\0';
  SG(request_info).cookie_data = cookies;
}

/* Each auto global whose build reads the request's strings, with its own callback. */
static struct {
  const char *name;
  zend_auto_global_callback original;
} reading[] = {{"_GET", NULL}, {"_COOKIE", NULL}, {"_REQUEST", NULL}, {"_SERVER", NULL}};

/* $_FILES' own callback, which only publishes the array the form read filled. */
static zend_auto_global_callback files_original;

/* $_FILES and $_POST are one read of the form: rfc1867_post_handler fills both as $_POST is built, so $_FILES' build
 * builds $_POST first while it waits to be built, whichever of them the app reads first. */
static bool build_files_after_post(zend_string *name) {
  zend_is_auto_global_str(ZEND_STRL("_POST"));
  return files_original(name);
}

static bool build_after_request_strings(zend_string *name) {
  build_request_strings();
  for (size_t i = 0; i < sizeof(reading) / sizeof(reading[0]); i++) {
    if (zend_string_equals_cstr(name, reading[i].name, strlen(reading[i].name))) {
      return reading[i].original(name);
    }
  }
  return false;
}

/* frankenphp_register_trusted_var */
static void register_trusted_var(zend_string *z_key, const char *value, size_t val_len, HashTable *ht) {
  zval z_value;
  ZVAL_STRINGL_FAST(&z_value, value, val_len);
  zend_hash_update_ind(ht, z_key, &z_value);
}

/* frankenphp_register_variables: $_SERVER holds this request's values alone, each from the request's bytes, and the header
 * fields of each name, joined by ", ", under HTTP_ and the name upper-cased with - as _. */
static void http_register_variables(zval *track_vars_array) {
  const http_request *r = current_request;
  if (r == NULL) {
    return;
  }
  build_request_strings();
  HashTable *ht = Z_ARRVAL_P(track_vars_array);
  zend_hash_extend(ht, 13 + r->field_count, 0);

  http_bytes server_name = r->host;
  for (size_t i = r->host.len; i > 0; i--) {
    if (r->host.ptr[i - 1] == ':') {
      server_name.len = i - 1;
      break;
    }
  }
  register_trusted_var(strings.request_method, r->method, strlen(r->method), ht);
  register_trusted_var(strings.request_uri, r->request_uri.ptr, r->request_uri.len, ht);
  register_trusted_var(strings.query_string, r->query_string.ptr, r->query_string.len, ht);
  register_trusted_var(strings.server_protocol, r->server_protocol, strlen(r->server_protocol), ht);
  register_trusted_var(strings.remote_addr, r->remote_addr, strlen(r->remote_addr), ht);
  register_trusted_var(strings.remote_port, r->remote_port, strlen(r->remote_port), ht);
  register_trusted_var(strings.server_port, r->server_port, strlen(r->server_port), ht);
  register_trusted_var(strings.server_name, server_name.ptr, server_name.len, ht);
  register_trusted_var(strings.script_filename, script_filename, strlen(script_filename), ht);
  register_trusted_var(strings.script_name, script_name, strlen(script_name), ht);
  zval software;
  ZVAL_STR(&software, strings.php_http);
  zend_hash_update_ind(ht, strings.server_software, &software);
  /* The scheme of the Authorization header php_handle_auth_data read, beside the PHP_AUTH_ variables the engine
   * registers from it. */
  if (SG(request_info).auth_user) {
    register_trusted_var(strings.auth_type, "Basic", sizeof("Basic") - 1, ht);
  } else if (SG(request_info).auth_digest) {
    register_trusted_var(strings.auth_type, "Digest", sizeof("Digest") - 1, ht);
  }

  char key[256];
  for (size_t i = 0; i < r->field_count; i++) {
    const http_field *f = &r->fields[i];
    bool seen = false;
    for (size_t k = 0; k < i && !seen; k++) {
      seen = r->fields[k].name.len == f->name.len && strncasecmp(r->fields[k].name.ptr, f->name.ptr, f->name.len) == 0;
    }
    if (seen || f->name.len + 6 > sizeof(key)) {
      continue;
    }
    memcpy(key, "HTTP_", 5);
    for (size_t j = 0; j < f->name.len; j++) {
      char c = f->name.ptr[j];
      key[5 + j] = c == '-' ? '_' : (c >= 'a' && c <= 'z' ? c - 32 : c);
    }
    key[5 + f->name.len] = '\0';
    smart_str joined = {0};
    smart_str_appendl(&joined, f->value.ptr, f->value.len);
    for (size_t k = i + 1; k < r->field_count; k++) {
      const http_field *other = &r->fields[k];
      if (other->name.len == f->name.len && strncasecmp(other->name.ptr, f->name.ptr, f->name.len) == 0) {
        smart_str_appendl(&joined, ", ", 2);
        smart_str_appendl(&joined, other->value.ptr, other->value.len);
      }
    }
    smart_str_0(&joined);
    php_register_variable_safe(key, ZSTR_VAL(joined.s), ZSTR_LEN(joined.s), track_vars_array);
    smart_str_free(&joined);
  }
}

/* frankenphp_update_request_context: the body's type and length, so sapi_activate reads a form or multipart body as the
 * request starts. */
static void update_request_context(void) {
  const http_request *r = current_request;
  SG(server_context) = &server_context;
  SG(sapi_headers).http_response_code = 200;
  SG(request_info).path_translated = script_filename;
  SG(request_info).request_method = r->method;
  SG(request_info).query_string = NULL;
  SG(request_info).request_uri = NULL;
  SG(request_info).content_type =
      r->content_type.len ? estrndup(r->content_type.ptr, r->content_type.len) : NULL;
  SG(request_info).content_length = (zend_long)r->body.len;
  body_read = 0;
  SG(request_info).proto_num = strcmp(r->server_protocol, "HTTP/1.0") == 0 ? 1000 : 1001;
  /* The Authorization field, NUL-terminated, from which the engine fills PHP_AUTH_USER, PHP_AUTH_PW and
   * PHP_AUTH_DIGEST. */
  char *authorization = NULL;
  for (size_t i = 0; i < r->field_count && authorization == NULL; i++) {
    const http_field *f = &r->fields[i];
    if (f->name.len == 13 && strncasecmp(f->name.ptr, "authorization", 13) == 0) {
      authorization = estrndup(f->value.ptr, f->value.len);
    }
  }
  php_handle_auth_data(authorization);
  if (authorization != NULL) {
    efree(authorization);
  }
}

/* frankenphp_free_request_context */
static void free_request_context(void) {
  if (SG(request_info).cookie_data != NULL) {
    free(SG(request_info).cookie_data);
    SG(request_info).cookie_data = NULL;
  }
  if (request_strings_built && SG(request_info).query_string != NULL) {
    efree(SG(request_info).query_string);
  }
  request_strings_built = false;
  if (SG(request_info).content_type != NULL) {
    efree((char *)SG(request_info).content_type);
  }
  SG(request_info).request_method = NULL;
  SG(request_info).query_string = NULL;
  SG(request_info).content_type = NULL;
  SG(request_info).path_translated = NULL;
  SG(request_info).request_uri = NULL;
}

/* frankenphp_release_super_globals_once */
static bool release_super_globals_once(void) {
  bool released = false;
  zend_auto_global *auto_global;
  zend_string *_env = ZSTR_KNOWN(ZEND_STR_AUTOGLOBAL_ENV);
  ZEND_HASH_MAP_FOREACH_PTR(CG(auto_globals), auto_global) {
    zval *value;
    if (auto_global->name == _env || !auto_global->auto_global_callback ||
        !(value = zend_hash_find(&EG(symbol_table), auto_global->name))) {
      continue;
    }
    zval *array = value;
    ZVAL_DEREF(array);
    if (Z_TYPE_P(array) == IS_ARRAY && zend_hash_num_elements(Z_ARRVAL_P(array)) == 0) {
      continue;
    }
    zval garbage;
    ZVAL_COPY_VALUE(&garbage, value);
    ZVAL_EMPTY_ARRAY(value);
    zval_ptr_dtor(&garbage);
    released = true;
  }
  ZEND_HASH_FOREACH_END();
  return released;
}

/* frankenphp_reset_super_globals: each auto global with a callback is built again the first time code reads it, as
 * php_hash_environment leaves $_SERVER under auto_globals_jit. $_FILES' array is freed, as FrankenPHP's reset frees
 * it, since the form read that fills it writes into PG(http_globals) itself, and an empty $_FILES the release kept would
 * still share the last request's array. */
static void reset_super_globals(void) {
  while (release_super_globals_once()) {
  }
  zval_ptr_dtor_nogc(&PG(http_globals)[TRACK_VARS_FILES]);
  ZVAL_UNDEF(&PG(http_globals)[TRACK_VARS_FILES]);
  zend_auto_global *auto_global;
  zend_string *_env = ZSTR_KNOWN(ZEND_STR_AUTOGLOBAL_ENV);
  ZEND_HASH_MAP_FOREACH_PTR(CG(auto_globals), auto_global) {
    if (auto_global->name != _env) {
      auto_global->armed = auto_global->auto_global_callback != NULL;
    }
  }
  ZEND_HASH_FOREACH_END();
}

/* frankenphp_reset_url_scanner */
static void reset_url_scanner(url_adapt_state_ex_t *ctx) {
  smart_str_free(&ctx->result);
  smart_str_free(&ctx->buf);
  smart_str_free(&ctx->tag);
  smart_str_free(&ctx->arg);
  smart_str_free(&ctx->attr_val);
  smart_str_free(&ctx->form_app);
  smart_str_free(&ctx->url_app);
  ctx->active = 0;
  ctx->tag_type = 0;
  ctx->attr_type = 0;
}

/* frankenphp_worker_request_startup */
static int worker_request_startup(void) {
  volatile int retval = SUCCESS;
  zval orig_user_error_handler;
  ZVAL_COPY_VALUE(&orig_user_error_handler, &EG(user_error_handler));
  ZVAL_UNDEF(&EG(user_error_handler));

  update_request_context();

  zend_try {
    php_output_activate();
    PG(header_is_being_sent) = 0;
    PG(connection_status) = PHP_CONNECTION_NORMAL;
    sapi_activate();
    /* No print sends the head: send_head does. A HEAD request's prints reach the log as any request's do, and the
     * server leaves the body out of its response. */
    SG(request_info).no_headers = 1;
    SG(request_info).headers_only = 0;
    if (PG(expose_php)) {
      sapi_add_header(SAPI_PHP_VERSION_HEADER, sizeof(SAPI_PHP_VERSION_HEADER) - 1, 1);
    }
    if (PG(output_handler) && PG(output_handler)[0]) {
      zval oh;
      ZVAL_STRING(&oh, PG(output_handler));
      php_output_start_user(&oh, 0, PHP_OUTPUT_HANDLER_STDFLAGS);
      zval_ptr_dtor(&oh);
    } else if (PG(output_buffering)) {
      php_output_start_user(NULL, PG(output_buffering) > 1 ? PG(output_buffering) : 0, PHP_OUTPUT_HANDLER_STDFLAGS);
    }
    /* No implicit flush, which the embed SAPI's implicit_flush=1 asks for: it flushes after every write, so the buffer
     * would never hold more than one write. */
    reset_super_globals();
    zend_module_entry *filter = zend_hash_str_find_ptr(&module_registry, ZEND_STRL("filter"));
    if (filter && filter->request_startup_func) {
      filter->request_startup_func(filter->type, filter->module_number);
    }
  }
  zend_catch { retval = FAILURE; }
  zend_end_try();

  ZVAL_COPY_VALUE(&EG(user_error_handler), &orig_user_error_handler);
  SG(sapi_started) = 1;
  return retval;
}

/* One INI setting the request changed back at its configured value, as zend_ini_deactivate's
 * zend_restore_ini_entry_cb sets it, which holds its zend_try in a function of its own, so no setjmp frame holds the
 * caller's loop. Restoring goes on when on_modify bails out, as zend_restore_ini_entry_cb's does. */
static void restore_ini_entry(zend_ini_entry *ini_entry) {
  if (!ini_entry->modified) {
    return;
  }
  if (ini_entry->on_modify) {
    zend_try {
      ini_entry->on_modify(ini_entry, ini_entry->orig_value, ini_entry->mh_arg1, ini_entry->mh_arg2,
                           ini_entry->mh_arg3, ZEND_INI_STAGE_DEACTIVATE);
    }
    zend_end_try();
  }
  if (ini_entry->value != ini_entry->orig_value) {
    zend_string_release(ini_entry->value);
  }
  ini_entry->value = ini_entry->orig_value;
  ini_entry->modifiable = ini_entry->orig_modifiable;
  ini_entry->modified = 0;
  ini_entry->orig_value = NULL;
  ini_entry->orig_modifiable = 0;
}

/* Each INI setting the request changed back at its configured value, then the table of changed settings emptied and
 * kept, so the worker's next request that changes one, as each request's first silenced call does, finds the table
 * allocated. */
static void restore_ini_entries(void) {
  if (!EG(modified_ini_directives)) {
    return;
  }
  zend_ini_entry *ini_entry;
  ZEND_HASH_MAP_FOREACH_PTR(EG(modified_ini_directives), ini_entry) { restore_ini_entry(ini_entry); }
  ZEND_HASH_FOREACH_END();
  zend_hash_clean(EG(modified_ini_directives));
}

/* frankenphp_worker_request_shutdown, with each INI setting the request changed back at its configured value, as
 * restore_ini_entries sets them, and each putenv() undone. */
static void worker_request_shutdown(void) {
  php_call_shutdown_functions();
  zend_try { php_output_end_all(); }
  zend_end_try();
  zend_try { send_head(); }
  zend_end_try();
  zend_module_entry *filter = zend_hash_str_find_ptr(&module_registry, ZEND_STRL("filter"));
  if (filter && filter->request_shutdown_func) {
    filter->request_shutdown_func(filter->type, filter->module_number);
  }
  zend_try { php_output_deactivate(); }
  zend_end_try();
  php_free_shutdown_functions();
  reset_url_scanner(&BG(url_adapt_session_ex));
  reset_url_scanner(&BG(url_adapt_output_ex));
  zend_try { sapi_deactivate(); }
  zend_end_try();
  free_request_context();
  restore_ini_entries();
  /* basic_functions.c's request shutdown, whose destructor of each entry undoes a putenv() of the request, so the
   * next request, on any worker, sees the environment the server started with. */
  tsrm_env_lock();
  zend_hash_clean(&BG(putenv_ht));
  tsrm_env_unlock();
}

/* The server's INI defaults, as sapi_cli_ini_defaults sets display_errors, which an INI file can still override:
 * expose_php off; post_max_size and upload_max_filesize 0, no limit, since the server answers a body past its own limit
 * with 413 before the app runs, so that limit is the one a body and an uploaded file meet; each error report logged, with no error_log, to stderr through
 * the embed SAPI's log_message, and never displayed in a response; and opcache.revalidate_freq 0, so a worker's PHP
 * request that starts on a new build checks each script's revision as it loads it, once per PHP request. */
static void http_ini_defaults(HashTable *configuration_hash) {
  zval value;
  ZVAL_NEW_STR(&value, zend_string_init("0", 1, 1));
  zend_hash_str_update(configuration_hash, "expose_php", sizeof("expose_php") - 1, &value);
  ZVAL_NEW_STR(&value, zend_string_init("0", 1, 1));
  zend_hash_str_update(configuration_hash, "post_max_size", sizeof("post_max_size") - 1, &value);
  ZVAL_NEW_STR(&value, zend_string_init("0", 1, 1));
  zend_hash_str_update(configuration_hash, "upload_max_filesize", sizeof("upload_max_filesize") - 1, &value);
  ZVAL_NEW_STR(&value, zend_string_init("0", 1, 1));
  zend_hash_str_update(configuration_hash, "display_errors", sizeof("display_errors") - 1, &value);
  ZVAL_NEW_STR(&value, zend_string_init("1", 1, 1));
  zend_hash_str_update(configuration_hash, "log_errors", sizeof("log_errors") - 1, &value);
  ZVAL_NEW_STR(&value, zend_string_init("0", 1, 1));
  zend_hash_str_update(configuration_hash, "opcache.revalidate_freq", sizeof("opcache.revalidate_freq") - 1, &value);
}

/* The defaults of `php-http run`: the server's, and no memory_limit, as a command-line program may use the machine's
 * memory and the operating system bounds it. A memory_limit in an ini file still wins, as any ini setting does. */
static void program_ini_defaults(HashTable *configuration_hash) {
  http_ini_defaults(configuration_hash);
  zval value;
  ZVAL_NEW_STR(&value, zend_string_init("-1", 2, 1));
  zend_hash_str_update(configuration_hash, "memory_limit", sizeof("memory_limit") - 1, &value);
}

/* A new object of `ce`, built by its constructor from `arguments`, as `new` builds one. False when the class is missing
 * or the constructor throws. */
static bool built(zval *object, zend_class_entry *ce, uint32_t count, zval *arguments, HashTable *named) {
  return ce != NULL && object_init_with_constructor(object, ce, count, arguments, named) == SUCCESS;
}

/* built for arguments of the types the constructor spells, so none is checked: see sharp_object_init_proven. */
static bool built_proven(zval *object, zend_class_entry *ce, uint32_t count, zval *arguments, HashTable *named) {
  return ce != NULL && sharp_object_init_proven(object, ce, count, arguments, named) == SUCCESS;
}

/* The string `value` holds, which php-http took from bytes it checked as UTF-8, marked as valid UTF-8. */
static void mark_valid(zval *value) {
  if (!ZSTR_IS_INTERNED(Z_STR_P(value))) {
    GC_ADD_FLAGS(Z_STR_P(value), IS_STR_VALID_UTF8);
  }
}

/* The refusal of an upload that PHP's form reader failed: 500 for a failure of the server's temporary folder, which no
 * request caused, and 400 for any other. */
#define UPLOAD_REFUSED_BY_SERVER 500
#define UPLOAD_REFUSED_BY_REQUEST 400

/* The refusal of the request's last request_of, 0 when its uploads read. */
static __thread int upload_refusal;

/* Appends to `list` the Sharp.Net.FormFile of each uploaded file `name`, `type`, `tmp_name`, `error` and `size` hold,
 * which are the values of one $_FILES entry of `field`, or the arrays of them that a `field[]` input gives, walked
 * together. An entry with no file chosen, error PHP_UPLOAD_ERROR_D, gives none, and a failed one sets `refusal`. */
static void uploaded_files(zval *list, zend_string *field, zval *name, zval *type, zval *tmp_name, zval *error, zval *size,
                           int *refusal) {
  if (Z_TYPE_P(name) == IS_ARRAY) {
    zval *others[4] = {type, tmp_name, error, size};
    zend_string *key;
    zend_ulong index;
    zval *child;
    ZEND_HASH_FOREACH_KEY_VAL(Z_ARRVAL_P(name), index, key, child) {
      zval *parts[4];
      bool found = true;
      for (size_t i = 0; i < 4; i++) {
        parts[i] = Z_TYPE_P(others[i]) != IS_ARRAY ? NULL
                   : key != NULL                   ? zend_hash_find(Z_ARRVAL_P(others[i]), key)
                                                   : zend_hash_index_find(Z_ARRVAL_P(others[i]), index);
        found = found && parts[i] != NULL;
      }
      if (found) {
        uploaded_files(list, field, child, parts[0], parts[1], parts[2], parts[3], refusal);
      }
    }
    ZEND_HASH_FOREACH_END();
    return;
  }
  if (Z_TYPE_P(error) != IS_LONG) {
    return;
  }
  zend_long code = Z_LVAL_P(error);
  if (code == PHP_UPLOAD_ERROR_D) {
    return;
  }
  if (code == PHP_UPLOAD_ERROR_E || code == PHP_UPLOAD_ERROR_F) {
    *refusal = UPLOAD_REFUSED_BY_SERVER;
    return;
  }
  if (code != PHP_UPLOAD_ERROR_OK) {
    if (*refusal == 0) {
      *refusal = UPLOAD_REFUSED_BY_REQUEST;
    }
    return;
  }
  if (Z_TYPE_P(name) != IS_STRING || Z_TYPE_P(type) != IS_STRING || Z_TYPE_P(tmp_name) != IS_STRING ||
      Z_TYPE_P(size) != IS_LONG || kept.form_file == NULL) {
    return;
  }
  zval arguments[5], file;
  ZVAL_STR_COPY(&arguments[0], field);
  ZVAL_COPY(&arguments[1], name);
  ZVAL_COPY(&arguments[2], type);
  ZVAL_COPY(&arguments[3], size);
  ZVAL_COPY(&arguments[4], tmp_name);
  bool made = built(&file, kept.form_file, 5, arguments, NULL);
  for (size_t i = 0; i < 5; i++) {
    zval_ptr_dtor(&arguments[i]);
  }
  if (made) {
    add_next_index_zval(list, &file);
  }
}

/* The request's form as PHP's reader filled it: `fields`, the $_POST array, and `files`, a list of the Sharp.Net.FormFile
 * of each uploaded file of $_FILES. The upload refusal of 400 or 500 that a failed upload gives, else 0. */
static int form_of(zval *fields, zval *files) {
  zend_is_auto_global_str(ZEND_STRL("_POST"));
  zend_is_auto_global_str(ZEND_STRL("_FILES"));
  zval *posted = &PG(http_globals)[TRACK_VARS_POST];
  if (Z_TYPE_P(posted) == IS_ARRAY) {
    ZVAL_COPY(fields, posted);
  } else {
    array_init(fields);
  }
  array_init(files);
  int refusal = 0;
  zval *uploaded = &PG(http_globals)[TRACK_VARS_FILES];
  if (Z_TYPE_P(uploaded) != IS_ARRAY) {
    return refusal;
  }
  zend_string *field;
  zval *entry;
  ZEND_HASH_FOREACH_STR_KEY_VAL(Z_ARRVAL_P(uploaded), field, entry) {
    if (field == NULL || Z_TYPE_P(entry) != IS_ARRAY) {
      continue;
    }
    zval *name = zend_hash_str_find(Z_ARRVAL_P(entry), ZEND_STRL("name"));
    zval *type = zend_hash_str_find(Z_ARRVAL_P(entry), ZEND_STRL("type"));
    zval *tmp_name = zend_hash_str_find(Z_ARRVAL_P(entry), ZEND_STRL("tmp_name"));
    zval *error = zend_hash_str_find(Z_ARRVAL_P(entry), ZEND_STRL("error"));
    zval *size = zend_hash_str_find(Z_ARRVAL_P(entry), ZEND_STRL("size"));
    if (name != NULL && type != NULL && tmp_name != NULL && error != NULL && size != NULL) {
      uploaded_files(files, field, name, type, tmp_name, error, size, &refusal);
    }
  }
  ZEND_HASH_FOREACH_END();

  return refusal;
}

/* Whether the Content-Type field names a form body, `application/x-www-form-urlencoded` or `multipart/form-data`, as
 * RFC 9110 section 8.3.1 compares a media type: in any case, its parameters and the spaces around it ignored. */
static bool is_form_content_type(http_bytes type) {
  size_t start = 0, end = 0;
  while (end < type.len && type.ptr[end] != ';') {
    end++;
  }
  while (start < end && (type.ptr[start] == ' ' || type.ptr[start] == '\t')) {
    start++;
  }
  while (end > start && (type.ptr[end - 1] == ' ' || type.ptr[end - 1] == '\t')) {
    end--;
  }
  size_t length = end - start;
  return (length == sizeof("application/x-www-form-urlencoded") - 1 &&
          strncasecmp(type.ptr + start, "application/x-www-form-urlencoded", length) == 0) ||
         (length == sizeof("multipart/form-data") - 1 && strncasecmp(type.ptr + start, "multipart/form-data", length) == 0);
}

/* The request's Sharp.Net.HttpRequest: its method's HttpMethod case, its url, `<scheme>://<host><request_uri>`, its
 * header fields by name, the fields of one name joined by ", " and the Cookie fields by "; " (RFC 9113 section 8.2.3),
 * and its body as Bytes, or null when it has none. False when its build throws. */
/* The host the client named, `Host` or HTTP/2's `:authority`, without its port: an IPv6 literal keeps its brackets. */
static void host_of(const http_request *r, zval *host) {
  size_t length = r->host.len;
  if (length > 0 && r->host.ptr[0] == '[') {
    const char *end = memchr(r->host.ptr, ']', r->host.len);
    length = end ? (size_t)(end - r->host.ptr) + 1 : length;
  } else {
    const char *colon = memchr(r->host.ptr, ':', r->host.len);
    length = colon ? (size_t)(colon - r->host.ptr) : length;
  }
  ZVAL_STRINGL(host, r->host.ptr, length);
  mark_valid(host);
}

static bool request_of(const http_request *r, zval *request) {
  zend_string *method_name = zend_string_init(r->method, strlen(r->method), false);
  zend_object *method = NULL;
  if (kept.method != NULL) {
    zend_enum_get_case_by_value(&method, kept.method, 0, method_name, true);
  }
  zend_string_release(method_name);
  if (method == NULL) {
    return false;
  }

  zval arguments[9];
  ZVAL_OBJ_COPY(&arguments[0], method);
  smart_str url = {0};
  smart_str_appends(&url, r->scheme);
  smart_str_appendl(&url, "://", 3);
  smart_str_appendl(&url, r->host.ptr, r->host.len);
  smart_str_appendl(&url, r->request_uri.ptr, r->request_uri.len);
  ZVAL_STR(&arguments[1], smart_str_extract(&url));
  mark_valid(&arguments[1]);
  zval fields;
  array_init_size(&fields, (uint32_t)r->field_count);
  for (size_t i = 0; i < r->field_count; i++) {
    const http_field *f = &r->fields[i];
    bool seen = false;
    for (size_t k = 0; k < i && !seen; k++) {
      seen = r->fields[k].name.len == f->name.len && strncasecmp(r->fields[k].name.ptr, f->name.ptr, f->name.len) == 0;
    }
    if (seen) {
      continue;
    }
    smart_str joined = {0};
    smart_str_appendl(&joined, f->value.ptr, f->value.len);
    for (size_t k = i + 1; k < r->field_count; k++) {
      const http_field *other = &r->fields[k];
      if (other->name.len == f->name.len && strncasecmp(other->name.ptr, f->name.ptr, f->name.len) == 0) {
        smart_str_appendl(&joined, f->name.len == 6 && strncasecmp(f->name.ptr, "cookie", 6) == 0 ? "; " : ", ", 2);
        smart_str_appendl(&joined, other->value.ptr, other->value.len);
      }
    }
    zval value;
    ZVAL_STR(&value, smart_str_extract(&joined));
    zend_string *name = zend_string_init(f->name.ptr, f->name.len, 0);
    zend_str_tolower(ZSTR_VAL(name), ZSTR_LEN(name));
    zend_symtable_update(Z_ARRVAL(fields), name, &value);
    zend_string_release(name);
  }
  zend_object *headers = sharp_map_of_type(Z_ARRVAL(fields), kept.headers_type);
  zval_ptr_dtor(&fields);
  if (headers == NULL) {
    zval_ptr_dtor(&arguments[0]);
    zval_ptr_dtor(&arguments[1]);
    return false;
  }
  ZVAL_OBJ(&arguments[2], headers);
  if (r->body.len > 0) {
    ZVAL_STRINGL(&arguments[3], r->body.ptr, r->body.len);
    sharp_bytes_of(&arguments[3]);
  } else {
    ZVAL_NULL(&arguments[3]);
  }
  ZVAL_NULL(&arguments[4]);
  zval form_fields;
  if (is_form_content_type(r->content_type)) {
    upload_refusal = form_of(&form_fields, &arguments[6]);
  } else {
    upload_refusal = 0;
    array_init(&form_fields);
    array_init(&arguments[6]);
  }
  zend_object *form = sharp_map_of_type(Z_ARRVAL(form_fields), kept.form_type);
  zval_ptr_dtor(&form_fields);
  if (form == NULL) {
    for (size_t i = 0; i < 4; i++) {
      zval_ptr_dtor(&arguments[i]);
    }
    zval_ptr_dtor(&arguments[6]);
    return false;
  }
  ZVAL_OBJ(&arguments[5], form);
  ZVAL_STRING(&arguments[7], r->remote_addr);
  mark_valid(&arguments[7]);
  host_of(r, &arguments[8]);
  bool made = built_proven(request, kept.request, 9, arguments, NULL);
  for (size_t i = 0; i < 9; i++) {
    zval_ptr_dtor(&arguments[i]);
  }
  return made;
}

/* The request's Sharp.Net.HttpContext, its HttpRequest and a new HttpResponseWriter over a SystemHttpResponseFeature, which writes
 * through this file's functions. False when its build throws. */
static bool context_of(const http_request *r, zval *context) {
  zval parts[2];
  if (!request_of(r, &parts[0])) {
    return false;
  }
  zval feature;
  if (!built_proven(&feature, kept.server_response, 0, NULL, NULL)) {
    zval_ptr_dtor(&parts[0]);
    return false;
  }
  bool writer_made = built_proven(&parts[1], kept.writer, 1, &feature, NULL);
  zval_ptr_dtor(&feature);
  if (!writer_made) {
    zval_ptr_dtor(&parts[0]);
    return false;
  }
  bool made = built_proven(context, kept.context, 2, parts, NULL);
  zval_ptr_dtor(&parts[0]);
  zval_ptr_dtor(&parts[1]);
  return made;
}

/* The status and the problem details of a request a BadHttpRequestException refused, which http_handle answers in
 * place of the 500 of any other throw. refused_status is 0 for a request no such throw ended. */
static __thread int refused_status;
static __thread smart_str refused_body;

/* Answers the request `thrown`, a BadHttpRequestException, refused: its status, and problem details, RFC 9457, whose
 * title is its message, as ASP.NET Core answers a BadHttpRequestException's status code. */
static void refuse_request(zend_object *thrown) {
  zval holder, *status, *message;
  status = zend_read_property(thrown->ce, thrown, ZEND_STRL("status"), true, &holder);
  message = zend_read_property(zend_ce_exception, thrown, ZEND_STRL("message"), true, &holder);
  refused_status = Z_TYPE_P(status) == IS_LONG && Z_LVAL_P(status) >= 400 && Z_LVAL_P(status) <= 499
                       ? (int)Z_LVAL_P(status)
                       : 400;
  zval details;
  array_init(&details);
  add_assoc_str(&details, "type",
                zend_strpprintf(0, "https://tools.ietf.org/html/rfc9110#section-15.5.%d", refused_status - 399));
  if (Z_TYPE_P(message) == IS_STRING) {
    add_assoc_str(&details, "title", zend_string_copy(Z_STR_P(message)));
  }
  add_assoc_long(&details, "status", refused_status);
  smart_str encoded = {0};
  php_json_encode(&encoded, &details, PHP_JSON_UNESCAPED_SLASHES | PHP_JSON_UNESCAPED_UNICODE);
  zval_ptr_dtor(&details);
  smart_str_free_ex(&refused_body, true);
  if (encoded.s) {
    smart_str_appendl_ex(&refused_body, ZSTR_VAL(encoded.s), ZSTR_LEN(encoded.s), true);
  }
  smart_str_0(&refused_body);
  smart_str_free(&encoded);
}

/* PHP's exception handler of each request's program, which sharp_run_program calls with an exception that escaped main,
 * inside the request's scope: the Logger the front controller's modules bind gets one error record, as ASP.NET Core's
 * exception handler middleware logs it, with the request's method and path as fields. A Logger that throws is written
 * to standard error, as any other failure of the server is. The handler leaves the request ending as an uncaught throw
 * ends it. */
static ZEND_FUNCTION(http_report_exception) {
  zend_object *thrown;
  ZEND_PARSE_PARAMETERS_START(1, 1)
  Z_PARAM_OBJ_OF_CLASS(thrown, zend_ce_throwable)
  ZEND_PARSE_PARAMETERS_END();
  (void)return_value;
  if (kept.bad_request != NULL && instanceof_function(thrown->ce, kept.bad_request)) {
    refuse_request(thrown);
    return;
  }
  zval logger;
  if (current_request == NULL || kept.front == NULL
      || !sharp_service_for(ZEND_STRL("Sharp\\Logging\\Logger"), kept.front, &logger)) {
    if (EG(exception)) {
      zend_exception_error(EG(exception), E_WARNING);
      zend_clear_exception();
    }
    zend_exception_error(thrown, E_WARNING);
    return;
  }
  size_t path_length = 0;
  while (path_length < current_request->request_uri.len && current_request->request_uri.ptr[path_length] != '?') {
    path_length++;
  }
  HashTable fields;
  zend_hash_init(&fields, 2, NULL, ZVAL_PTR_DTOR, false);
  zval value;
  ZVAL_STRING(&value, current_request->method);
  mark_valid(&value);
  zend_hash_str_add_new(&fields, ZEND_STRL("method"), &value);
  ZVAL_STRINGL(&value, current_request->request_uri.ptr, path_length);
  mark_valid(&value);
  zend_hash_str_add_new(&fields, ZEND_STRL("path"), &value);
  zval arguments[3];
  ZVAL_STRING(&arguments[0], "An unhandled exception has occurred while executing the request.");
  mark_valid(&arguments[0]);
  zend_object *map = sharp_map_of_type(&fields, kept.fields_type);
  zend_hash_destroy(&fields);
  if (map != NULL) {
    ZVAL_OBJ(&arguments[1], map);
    ZVAL_OBJ_COPY(&arguments[2], thrown);
    zend_function *error = zend_hash_str_find_ptr(&Z_OBJCE(logger)->function_table, ZEND_STRL("error"));
    zend_call_known_instance_method(error, Z_OBJ(logger), NULL, 3, arguments);
    zval_ptr_dtor(&arguments[1]);
    zval_ptr_dtor(&arguments[2]);
  }
  zval_ptr_dtor(&arguments[0]);
  zval_ptr_dtor(&logger);
  if (EG(exception)) {
    zend_exception_error(EG(exception), E_WARNING);
    zend_clear_exception();
  }
}

static zend_internal_function exception_reporter = {
    .type = ZEND_INTERNAL_FUNCTION,
    .fn_flags = ZEND_ACC_PUBLIC,
    .handler = ZEND_FN(http_report_exception),
};

/* Runs the front controller's program, spec section 27, inside this function's frame, which the unwind exit of a
 * program that ends with a status marks. The request's HttpContext is in the request's scope, for the main that takes
 * it and each scoped service that does. A build of the context that throws ends the request as a throw that escapes
 * main ends it. */
static ZEND_FUNCTION(http_front_controller) {
  ZEND_PARSE_PARAMETERS_NONE();
  (void)return_value;
  if (Z_TYPE(EG(user_exception_handler)) == IS_UNDEF) {
    zend_create_fake_closure(&EG(user_exception_handler), (zend_function *)&exception_reporter, NULL, NULL, NULL);
  }
  if (kept.front == NULL) {
    zend_throw_error(NULL, "Class \"%s\" not found", front_class ? ZSTR_VAL(front_class) : script_filename);
    return;
  }
  zval context;
  if (!context_of(current_request, &context)) {
    if (!EG(exception)) {
      zend_throw_error(NULL, "php-http could not build the request's Sharp.Net.HttpContext");
    }
    return;
  }
  if (upload_refusal == UPLOAD_REFUSED_BY_SERVER) {
    zval_ptr_dtor(&context);
    zend_throw_error(NULL, "php-http could not keep the request's uploaded files: PHP's temporary folder is unusable");
    return;
  }
  if (upload_refusal == UPLOAD_REFUSED_BY_REQUEST) {
    zval_ptr_dtor(&context);
    SG(sapi_headers).http_response_code = UPLOAD_REFUSED_BY_REQUEST;
    return;
  }
  sharp_run_program(kept.front, &context);
  zval_ptr_dtor(&context);
}

static zend_internal_function front_controller = {
    .type = ZEND_INTERNAL_FUNCTION,
    .fn_flags = ZEND_ACC_PUBLIC,
    .handler = ZEND_FN(http_front_controller),
};

/* Before php_embed_init: the server's SAPI callbacks in the embed SAPI's place, and the front controller of `script`,
 * whose project's autoloader is the .sharp/autoload.php of the nearest folder above it that holds one, as the engine
 * finds a program's. Fails when no folder holds one. */
int http_sapi_init(const char *script) {
  php_embed_module.startup = http_startup;
  php_embed_module.ub_write = http_ub_write;
  php_embed_module.flush = http_sapi_flush;
  php_embed_module.send_headers = http_send_headers;
  php_embed_module.read_cookies = http_read_cookies;
  php_embed_module.read_post = http_read_post;
  php_embed_module.register_server_variables = http_register_variables;
  php_embed_module.ini_defaults = http_ini_defaults;
  init_strings();

  script_filename = strdup(script);
  const char *base = strrchr(script, '/');
  size_t name_length = strlen(base ? base : script) + 2;
  script_name = malloc(name_length);
  snprintf(script_name, name_length, "/%s", base ? base + 1 : script);
  size_t folder = base ? (size_t)(base - script) : 0;
  while (folder > 0) {
    size_t length = folder + sizeof("/.sharp/autoload.php");
    autoload = malloc(length);
    snprintf(autoload, length, "%.*s/.sharp/autoload.php", (int)folder, script);
    struct stat status;
    if (stat(autoload, &status) == 0) {
      compiled_folder = strndup(autoload, length - sizeof("/autoload.php"));
      return SUCCESS;
    }
    free(autoload);
    autoload = NULL;
    while (folder > 0 && script[--folder] != '/') {
    }
  }
  return FAILURE;
}

/* What a program prints goes to the process's standard output, as it does under `dotnet run`. */
static size_t program_ub_write(const char *str, size_t str_length) {
  size_t written = 0;
  while (written < str_length) {
    ssize_t count = write(STDOUT_FILENO, str + written, str_length - written);
    if (count < 0) {
      if (errno == EINTR) {
        continue;
      }
      break;
    }
    written += (size_t)count;
  }
  return str_length;
}

static const char *program_script = "";

/* What a PHP tool reads of its own command line from $_SERVER, as Composer's and PHPUnit's entry points do: the process's
 * environment, and the script's name and path. */
static void program_register_variables(zval *track_vars_array) {
  php_import_environment_variables(track_vars_array);
  size_t length = strlen(program_script);
  php_register_variable_safe("PHP_SELF", program_script, length, track_vars_array);
  php_register_variable_safe("SCRIPT_NAME", program_script, length, track_vars_array);
  php_register_variable_safe("SCRIPT_FILENAME", program_script, length, track_vars_array);
  php_register_variable_safe("PATH_TRANSLATED", program_script, length, track_vars_array);
  php_register_variable_safe("DOCUMENT_ROOT", "", 0, track_vars_array);
}

/* The SAPI of `php-http run`: the module of the web host beside the engine's, so every function the host registers
 * exists in a program too, with the output going to standard output. */
void http_program_init(const char *compiled) {
  compiled_folder = compiled ? strdup(compiled) : NULL;
  php_embed_module.startup = http_startup;
  php_embed_module.ub_write = program_ub_write;
  php_embed_module.ini_defaults = program_ini_defaults;
  php_embed_module.register_server_variables = program_register_variables;
}

/* Runs the file at `file` as the engine's one request and returns its exit status. */
int http_program_run(const char *file) {
  volatile int status = 0;
  program_script = file;
  zend_first_try {
    zend_file_handle handle;
    zend_stream_init_filename(&handle, file);
    CG(skip_shebang) = 1;
    php_execute_script(&handle);
    status = EG(exit_status);
    zend_destroy_file_handle(&handle);
  }
  zend_end_try();
  return status;
}

/* The engine's part of a fork, in the copy: what pcntl_fork() does, and random numbers of its own, so two copies name no
 * temporary file alike. */
void http_copied(void) {
  php_child_init();
  zend_accel_keeps_own = true;
  RANDOM_G(combined_lcg_seeded) = false;
  RANDOM_G(mt19937_seeded) = false;
  RANDOM_G(fallback_seed_state).initialized = false;
}

/* Ends the request of a program whose process ends with it: its shutdown functions, destructors and buffers, without
 * the engine's own end, which only gives back memory. */
void http_program_end(void) {
  php_request_shutdown(NULL);
  fflush(NULL);
}

/* A whole number of bytes `text`, a line of cgroup v2's memory.max, spells, or 0 when it spells none, as its "max" does. */
static size_t bytes_of(const char *text) {
  if (!text || *text < '0' || *text > '9') {
    return 0;
  }
  char *end;
  unsigned long long bytes = strtoull(text, &end, 10);
  return *end == '\0' || *end == '\n' ? (size_t)bytes : 0;
}

/* The memory every worker shares when [server] sets no heap-hard-limit: three quarters of the container's limit, cgroup
 * v2's memory.max, when it holds a number, else three quarters of the machine's memory: the quarter left holds the
 * engine's own allocations, which no heap counts, and the system's. */
static size_t memory_budget(void) {
  FILE *limit = fopen("/sys/fs/cgroup/memory.max", "r");
  if (limit) {
    char text[32] = {0};
    size_t bytes = fgets(text, sizeof(text), limit) ? bytes_of(text) : 0;
    fclose(limit);
    if (bytes) {
      return bytes / 4 * 3;
    }
  }
  return (size_t)sysconf(_SC_PHYS_PAGES) * (size_t)sysconf(_SC_PAGESIZE) / 4 * 3;
}

/* After php_embed_init and before the first worker starts: the process's memory budget, `heap_hard_limit` bytes, [server]'s
 * heap-hard-limit, or memory_budget's share when it is 0, which takes the place of memory_limit, so a request past it ends
 * alone and no heap's hard limit ends the process; and the name a trace gives the front controller's frame. */
void http_engine_init(size_t heap_hard_limit) {
  zend_mm_set_process_budget(heap_hard_limit ? heap_hard_limit : memory_budget());
  front_controller.function_name = persistent_string("main", 4);
  exception_reporter.function_name = persistent_string("report_exception", 16);
}

/* text as a PHP single-quoted string literal, into `out`. */
static void quoted(smart_str *out, const char *text) {
  smart_str_appendc(out, '\'');
  for (; *text; text++) {
    if (*text == '\'' || *text == '\\') {
      smart_str_appendc(out, '\\');
    }
    smart_str_appendc(out, *text);
  }
  smart_str_appendc(out, '\'');
}

/* The project's autoloader, then the front controller's file, which code requires, so it declares its class and runs
 * nothing, spec section 27. The class is the one the file declares. A throw, as a unit out of date or refused gives,
 * is reported as PHP reports an uncaught one. */
static int load_front_controller(void) {
  smart_str code = {0};
  smart_str_appends(&code, "require ");
  quoted(&code, autoload);
  smart_str_appends(&code, "; require ");
  quoted(&code, script_filename);
  smart_str_appendc(&code, ';');
  smart_str_0(&code);
  zend_result loaded = FAILURE;
  zend_try { loaded = zend_eval_stringl_ex(ZSTR_VAL(code.s), ZSTR_LEN(code.s), NULL, "php-http", true); }
  zend_end_try();
  smart_str_free(&code);
  if (loaded == FAILURE || EG(exception)) {
    return FAILURE;
  }

  front_class = NULL;
  zend_class_entry *ce;
  ZEND_HASH_REVERSE_FOREACH_PTR(EG(class_table), ce) {
    if (ce->type == ZEND_USER_CLASS && ce->info.user.filename &&
        strcmp(ZSTR_VAL(ce->info.user.filename), script_filename) == 0) {
      front_class = ce->name;
      break;
    }
  }
  ZEND_HASH_FOREACH_END();
  if (front_class == NULL) {
    return FAILURE;
  }

  for (size_t i = 0; i < sizeof(reading) / sizeof(reading[0]); i++) {
    zend_auto_global *auto_global = zend_hash_str_find_ptr(CG(auto_globals), reading[i].name, strlen(reading[i].name));
    if (auto_global != NULL && auto_global->auto_global_callback != NULL &&
        auto_global->auto_global_callback != build_after_request_strings) {
      reading[i].original = auto_global->auto_global_callback;
      auto_global->auto_global_callback = build_after_request_strings;
    }
  }
  zend_auto_global *files = zend_hash_str_find_ptr(CG(auto_globals), ZEND_STRL("_FILES"));
  if (files != NULL && files->auto_global_callback != NULL && files->auto_global_callback != build_files_after_post) {
    files_original = files->auto_global_callback;
    files->auto_global_callback = build_files_after_post;
  }
  return SUCCESS;
}

/* Whether the worker's PHP request is open: started, with the front controller loaded. */
static __thread bool request_open;
/* Whether the worker's last start failed because a singleton of the app's modules could not be built. */
static __thread bool singleton_failed;

/* The worker's request timer, which the server's heartbeat fires from its own thread once a request runs past
 * request-timeout: whether it fired, the worker's EG(timed_out) and EG(vm_interrupt), which the engine reads as it
 * reads PHP's own timer, ending the request through zend_timeout, and the worker's thread, which the firing interrupts
 * out of a blocking call. */
typedef struct {
  atomic_bool fired;
  zend_atomic_bool *timed_out;
  zend_atomic_bool *vm_interrupt;
  zend_atomic_bool *unwinding;
  pthread_t thread;
} http_timer;

static __thread http_timer timer;

/* request-timeout in seconds, 0 for none, which the worker's PHP request names as its execution time limit when the
 * timer ends it. */
static __thread zend_long timeout_seconds;

/* The class `name` names, or NULL when none loads. */
static zend_class_entry *class_named(const char *name, size_t length) {
  zend_string *class_name = zend_string_init(name, length, false);
  zend_class_entry *ce = zend_lookup_class(class_name);
  zend_string_release(class_name);
  return ce;
}

/* Resolves the classes kept for the worker's requests, once the build of the front class has run. */
static void keep_classes(void) {
  kept.front = zend_lookup_class(front_class);
  kept.method = class_named(ZEND_STRL("Sharp\\Net\\HttpMethod"));
  kept.request = class_named(ZEND_STRL("Sharp\\Net\\HttpRequest"));
  kept.server_response = class_named(ZEND_STRL("Sharp\\Net\\SystemHttpResponseFeature"));
  kept.writer = class_named(ZEND_STRL("Sharp\\Net\\HttpResponseWriter"));
  kept.context = class_named(ZEND_STRL("Sharp\\Net\\HttpContext"));
  kept.form_file = class_named(ZEND_STRL("Sharp\\Net\\FormFile"));
  kept.bad_request = class_named(ZEND_STRL("Sharp\\Net\\BadHttpRequestException"));
  kept.headers_type = sharp_type_list(ZEND_STRL("string, string"));
  kept.form_type = sharp_type_list(ZEND_STRL("int|string, Any?"));
  kept.fields_type = sharp_type_list(ZEND_STRL("string, Any"));
}

/* Drops the headers a PHP request's shutdown sent through http_send_headers, which no HTTP response carries. */
static void drop_response_headers(void) {
  if (response_headers.s) {
    ZSTR_LEN(response_headers.s) = 0;
  }
}

/* Starts the worker's PHP request on the build the server took last: the front controller loaded, and its services
 * built, spec section 27, so no request pays for them. The build's request state then ends as each HTTP request's
 * does, through worker_request_shutdown, as frankenphp_handle_request ends a worker's first request before it handles
 * one, so the headers its output sent are freed and each request's startup activates a SAPI the last one deactivated.
 * A start whose load or build fails ends the PHP request it started, so the next one starts from nothing. The startup arms PHP's own timer for the limit EG(timeout_seconds)
 * holds, which is set to 0 before it, so PHP's timer stays off: the heartbeat's http_time_out alone ends a request past
 * request-timeout, which a timer PHP armed would end first, with no 504. request-timeout's seconds go in after the
 * startup, so the error that ends such a request names them. The headers its shutdown sends, PHP's default
 * Content-type among them, are dropped, so the first HTTP request on the worker starts with none, as end_request's do. */
static bool open_request(void) {
  memset(&kept, 0, sizeof(kept));
  EG(timeout_seconds) = 0;
  bool opened = php_request_startup() == SUCCESS;
  EG(timeout_seconds) = timeout_seconds;
  singleton_failed = false;
  if (opened && (load_front_controller() == FAILURE || !sharp_build_program(front_class))) {
    singleton_failed = sharp_singleton_failed();
    if (EG(exception)) {
      zend_clear_exception();
    }
    php_request_shutdown(NULL);
    opened = false;
  }
  if (opened) {
    keep_classes();
    worker_request_shutdown();
  }
  drop_response_headers();
  return opened;
}

/* Ends the worker's PHP request as its thread stops. The shutdown follows `request`'s startup, so it finds the state of an HTTP request that ended early, which http_handle
 * ends the same way. The headers it sends are dropped. */
static void end_request(const http_request *request) {
  current_request = request;
  worker_request_startup();
  current_request = NULL;
  free_request_context();
  php_request_shutdown(NULL);
  request_open = false;
  drop_response_headers();
}

/* The project's .sharp folder, whose generations folder holds each build a compile published, the newest the highest
 * number. */
const char *http_compiled_folder(void) { return compiled_folder; }

/* Trusts the build whose ref is at `ref`, of `length` bytes, below the .sharp folder, the newest in
 * .sharp/generations, so each worker that starts on it runs it as compiled. `ref` ends in no NUL, so its bytes are copied by their length: PHP's snprintf runs strlen on a %.*s argument before it
 * applies the precision. */
void http_take_build(const char *ref, size_t length) {
  size_t compiled_length = strlen(compiled_folder);
  size_t path_length = compiled_length + 1 + length;
  char *path = malloc(path_length + 1);
  memcpy(path, compiled_folder, compiled_length);
  path[compiled_length] = '/';
  memcpy(path + compiled_length + 1, ref, length);
  path[path_length] = '\0';
  sharp_trust_generation(path, path_length);
  free(path);
}

#define PROBLEM_TYPE "\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.6."
#define PROBLEM_HEADERS "content-type: application/problem+json\n"

/* The response of a request that failed, with `status` 500 or 504: the one header application/problem+json and the
 * default problem details of that status, as ASP.NET Core's exception handler writes them. */
static void respond_problem(http_response *response, int status) {
  static const char internal_error[] =
      "{" PROBLEM_TYPE "1\",\"title\":\"An error occurred while processing your request.\",\"status\":500}";
  static const char gateway_timeout[] = "{" PROBLEM_TYPE "5\",\"title\":\"Gateway Timeout\",\"status\":504}";
  const char *body = status == 504 ? gateway_timeout : internal_error;

  response->status = status;
  response->headers = PROBLEM_HEADERS;
  response->headers_len = sizeof(PROBLEM_HEADERS) - 1;
  response->body = body;
  response->body_len = status == 504 ? sizeof(gateway_timeout) - 1 : sizeof(internal_error) - 1;
}

/* What a request whose program threw answers, unless its response already started: the refusal's problem details, else
 * those of a 500, and none of the request's headers. The server writes it over what the request held, at the request's
 * end, or at the response's end where the program still runs what `onCompleted` kept. */
static void answer_throw(void) {
  if (EG(exit_status) != 101 || response_flushed) {
    return;
  }
  http_response problem;
  if (refused_status != 0 && refused_body.s != NULL) {
    problem = (http_response){.status = refused_status,
                              .headers = PROBLEM_HEADERS,
                              .headers_len = sizeof(PROBLEM_HEADERS) - 1,
                              .body = ZSTR_VAL(refused_body.s),
                              .body_len = ZSTR_LEN(refused_body.s)};
  } else {
    respond_problem(&problem, atomic_load(&timer.fired) ? 504 : 500);
  }
  response_status = problem.status;
  if (response_headers.s) {
    ZSTR_LEN(response_headers.s) = 0;
  }
  if (response_body.s) {
    ZSTR_LEN(response_body.s) = 0;
  }
  smart_str_appendl_ex(&response_headers, problem.headers, problem.headers_len, true);
  smart_str_appendl_ex(&response_body, problem.body, problem.body_len, true);
}

/* SIGURG's handler, which does nothing: its arrival alone makes the worker's blocking call return EINTR. */
static void interrupted(int signal) { (void)signal; }

/* Installs SIGURG's handler without SA_RESTART, so a call the signal arrives in returns instead of going on. The signal
 * is ignored by default, which interrupts no call. */
static void install_interrupt(void) {
  struct sigaction action = {0};
  action.sa_handler = interrupted;
  sigemptyset(&action.sa_mask);
  sigaction(SIGURG, &action, NULL);
}

static pthread_once_t interrupt_installed = PTHREAD_ONCE_INIT;

/* On each worker thread as it starts: its own PHP context, its request timer with request-timeout's `seconds`, 0 for
 * none, and the PHP request it keeps open. The worker's max_execution_time, which the embed SAPI's INI sets to 0, can't
 * change at run time, so set_time_limit and ini_set return false, as on any system-only setting. Whether that request is
 * open: a worker whose start fails starts it again on its next request. */
/* Whether the last start of the calling worker failed because a singleton of its app could not be built. */
bool http_worker_singleton_failed(void) { return singleton_failed; }

bool http_worker_start(int64_t seconds) {
  ts_resource_ex(0, NULL);
  ZEND_TSRMLS_CACHE_UPDATE();
  pthread_once(&interrupt_installed, install_interrupt);
  timer.timed_out = &EG(timed_out);
  timer.vm_interrupt = &EG(vm_interrupt);
  timer.unwinding = sharp_async_unwinding_flag();
  timer.thread = pthread_self();
  timeout_seconds = (zend_long)seconds;
  zend_ini_entry *time_limit = zend_hash_str_find_ptr(EG(ini_directives), ZEND_STRL("max_execution_time"));
  if (time_limit) {
    time_limit->modifiable = ZEND_INI_SYSTEM;
  }
  request_open = open_request();
  return request_open;
}

/* The calling worker's request timer, which http_time_out takes. */
void *http_worker_timer(void) { return &timer; }

/* Before the calling worker's request starts: its timer unfired, and the engine's flags it set cleared. */
void http_timer_reset(void) {
  if (atomic_exchange(&timer.fired, false)) {
    zend_atomic_bool_store(timer.timed_out, false);
    zend_atomic_bool_store(timer.vm_interrupt, false);
  }
}

/* From the server's heartbeat: fires `worker_timer`, a worker's http_worker_timer, whose request ran past
 * request-timeout, by setting the flags PHP's own timer sets, then sends its worker SIGURG, so a call it waits in
 * returns and the engine ends the request at its next opcode. The heartbeat fires an overdue request again each beat,
 * so a signal that arrives before such a call is sent again while it waits. It fires no more a worker whose awaited
 * calls are unwinding, spec section 34, so their cleanup runs to its end. */
void http_time_out(void *worker_timer) {
  http_timer *fired = worker_timer;
  if (zend_atomic_bool_load(fired->unwinding)) {
    return;
  }
  atomic_store(&fired->fired, true);
  zend_atomic_bool_store(fired->timed_out, true);
  zend_atomic_bool_store(fired->vm_interrupt, true);
  pthread_kill(fired->thread, SIGURG);
}

/* One HTTP request: the worker's PHP request started first when it isn't open, the last request's superglobals released, the request's startup, the front controller's main in a
 * scope of its own, spec section 32, then the request's shutdown. An exit, an uncaught throw, a fatal error or the
 * memory budget ends the worker's PHP request, so the next request starts a new one and finds clean state, and so does a
 * request that ran a plain PHP file through PhpGlobals.include, whose classes and functions the next request declares
 * again, as each request of PHP-FPM does. The response
 * is what the request sent, or a 500 when such an end sent nothing, or when the worker's PHP request fails to start,
 * and a 504 for an end that sent nothing because the request ran past request-timeout, each with problem details and
 * none of the request's headers. A panic, the uncaught throw, fatal error or memory budget that ends a program with
 * 101 as spec section 27 says, answers 500 with problem details unless the request flushed its response, and its
 * report goes to stderr only. Returns whether
 * the worker's PHP request is open after it. */
bool http_handle(const http_request *request, http_response *response) {
  if (!request_open) {
    request_open = open_request();
    if (!request_open) {
      respond_problem(response, 500);
      return false;
    }
  }
  current_request = request;
  response_status = 200;
  response_flushed = false;
  response_finished = false;
  refused_status = 0;
  EG(exit_status) = 0;
  if (worker_request_startup() == FAILURE) {
    current_request = NULL;
    respond_problem(response, 500);
    return request_open;
  }

  bool ended = false;
  sharp_opened_scope opened = sharp_scope_open();
  zend_try {
    zval retval;
    ZVAL_UNDEF(&retval);
    zend_fcall_info_cache cache = empty_fcall_info_cache;
    cache.function_handler = (zend_function *)&front_controller;
    zend_fcall_info call = empty_fcall_info;
    call.size = sizeof(call);
    call.retval = &retval;
    zend_call_function(&call, &cache);
    zval_ptr_dtor(&retval);
    sharp_scope_close(opened);
    ended = EG(exception) != NULL;
  }
  zend_catch { ended = true; }
  zend_end_try();

  bool panicked = ended && EG(exit_status) == 101;
  if (ended || sharp_included_global()) {
    if (EG(exception)) {
      zend_clear_exception();
    }
    free_request_context();
    php_request_shutdown(NULL);
    request_open = false;
  } else {
    worker_request_shutdown();
  }

  if (panicked) {
    answer_throw();
  }
  smart_str_0(&response_headers);
  smart_str_0(&response_body);
  bool sent = response_flushed || (response_body.s && ZSTR_LEN(response_body.s) > 0);
  if (ended && !sent) {
    respond_problem(response, atomic_load(&timer.fired) ? 504 : 500);
  } else {
    response->status = response_status;
    response->headers = response_headers.s ? ZSTR_VAL(response_headers.s) : "";
    response->headers_len = response_headers.s ? ZSTR_LEN(response_headers.s) : 0;
    response->body = response_body.s ? ZSTR_VAL(response_body.s) : "";
    response->body_len = response_body.s ? ZSTR_LEN(response_body.s) : 0;
  }
  current_request = NULL;

  return request_open;
}

/* After the server copied the response out. */
void http_response_free(void) {
  smart_str_free_ex(&response_headers, true);
  smart_str_free_ex(&response_body, true);
  smart_str_free_ex(&refused_body, true);
}

/* On each worker thread as it stops: the PHP request it holds ends through end_request,
 * on a request of no fields, then the buffers that shutdown wrote to are freed, and the thread's own PHP context,
 * whose globals' destructors read the thread they run on, so the engine's shutdown finds no worker's state left. */
void http_worker_stop(void) {
  if (request_open) {
    static const http_request stopping = {
        .method = "GET", .scheme = "http", .server_protocol = "HTTP/1.1", .remote_addr = "", .remote_port = "", .server_port = ""};
    end_request(&stopping);
  }
  http_response_free();
  ts_free_thread();
}
