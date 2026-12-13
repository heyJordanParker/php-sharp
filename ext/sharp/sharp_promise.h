/* Spec section 34: the engine functions the standard library's `Promise` runs on. `Promise.run` starts its body on a
 * fiber, and `Promise.await` parks the fiber it runs on until the promise it waits for settles, then resumes it. A PHP#
 * class can't keep a callback that captures, spec section 29, so the fibers are held as objects and these functions
 * start, suspend and resume them. */
#ifndef SHARP_PROMISE_H
#define SHARP_PROMISE_H

#include "php.h"

ZEND_FUNCTION(Sharp_Internal_fiberStart);
ZEND_FUNCTION(Sharp_Internal_fiberSuspend);
ZEND_FUNCTION(Sharp_Internal_fiberCurrent);
ZEND_FUNCTION(Sharp_Internal_fiberResume);

#endif
