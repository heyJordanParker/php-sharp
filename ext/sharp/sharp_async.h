/* Spec section 34: the engine functions behind `async` and `await`. A call of an `async` method gives the generator
 * that runs its body. `await e` is `yield from \Sharp\Internal\claim(e)`, and a program's driver runs the generator a
 * handler gives, serving each request a library I/O member yields to it. */
#ifndef SHARP_ASYNC_H
#define SHARP_ASYNC_H

#include "php.h"

ZEND_FUNCTION(Sharp_Internal_claim);
ZEND_FUNCTION(Sharp_Internal_drive);
ZEND_FUNCTION(Sharp_Internal_expire);
ZEND_FUNCTION(Sharp_Internal_scoped);
ZEND_FUNCTION(Sharp_Internal_scopeValue);
ZEND_FUNCTION(Sharp_Internal_request);
ZEND_FUNCTION(Sharp_Internal_http);
ZEND_FUNCTION(Sharp_Internal_httpClosing);

/* Names the values `httpClosing` gives to the engine, once as it starts. */
void sharp_async_startup(int module_number);

/* Runs the generator `async`, a handler's call, until it returns, and gives what it returns in `return_value`. An
 * exception it throws stays the exception of the engine. */
ZEND_API void sharp_async_drive(zval *async, zval *return_value);

void sharp_scopes_end(void);

/* What the call chain of the code that runs `execute_data`'s caller carries under `key`, NULL when it carries none. */
zval *sharp_scope_value(zend_execute_data *execute_data, zend_string *key);

/* The running task carries `to` in place of `from`, the scope it carried, so the rest of its call chain builds in `to`.
 * It changes nothing when no task runs, or the running one carries another scope. */
void sharp_task_scope_replace(sharp_scope *from, sharp_scope *to);

#endif
