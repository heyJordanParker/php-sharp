/* The threads list.parallel() runs a list's work on, spec section 12, see sharp_pool.c. */

#ifndef SHARP_POOL_H
#define SHARP_POOL_H

#include "php.h"

/* Calls `function` on each of `items`, on every core when it can, and writes each result at its item's place in
 * `results`, which holds UNDEF for each. After an exception, the results from the item that threw stay UNDEF. */
void sharp_pool_run(HashTable *items, zend_fcall_info *fci, zend_fcall_info_cache *function, zval *results);

void sharp_pool_startup(void);
void sharp_pool_shutdown(void);
/* Whether the calling thread is one of the pool's. */
bool sharp_pool_thread_runs(void);

/* The .sharp/autoload.php of the project `file` is in, or NULL outside one, spec section 27. */
zend_string *sharp_autoload_of(const zend_string *file);

#endif
