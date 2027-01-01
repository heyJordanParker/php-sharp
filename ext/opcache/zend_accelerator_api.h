/*
   +----------------------------------------------------------------------+
   | Zend OPcache                                                         |
   +----------------------------------------------------------------------+
   | Copyright (c) The PHP Group                                          |
   +----------------------------------------------------------------------+
   | This source file is subject to version 3.01 of the PHP license,      |
   | that is bundled with this package in the file LICENSE, and is        |
   | available through the world-wide-web at the following url:           |
   | https://www.php.net/license/3_01.txt                                 |
   | If you did not receive a copy of the PHP license and are unable to   |
   | obtain it through the world-wide-web, please send a note to          |
   | license@php.net so we can mail you a copy immediately.               |
   +----------------------------------------------------------------------+
*/

#ifndef ZEND_ACCELERATOR_API_H
#define ZEND_ACCELERATOR_API_H

#include "Zend/zend_portability.h"
#include "Zend/zend_compile.h"

BEGIN_EXTERN_C()

/* Returns true during preloading */
ZEND_API bool opcache_preloading(void);

/* Returns true from the moment opcache has no room left until it restarts, which it does once no request reads it.
 * Meanwhile a request that starts compiles each file for itself. */
ZEND_API bool zend_accel_restart_pending(void);

/* A file compiled, optimized by `optimization_level`, into the bytes opcache's file cache would hold for it, in memory
 * the process owns, whether or not opcache started. `parse` fills CG(ast) in place of the PHP parser, and may be NULL. */
ZEND_API zend_string *zend_accel_compile_to_string(zend_file_handle *file_handle, int (*parse)(void),
	zend_long optimization_level);

/* Those bytes declared and given as the file's main op array, with `filename` as the name of the file in place of the
 * name it compiled under. */
ZEND_API zend_op_array *zend_accel_load_from_string(const char *bytes, size_t length, zend_string *filename);

/* Set by an extension that stores the scripts of files it compiled ahead of time: for a file it stores a script for, it
 * gives true with `bytes` the stored script and `revision` the time opcache validates it by, or true with no bytes when
 * the file is refused, with the exception thrown. False for any other file. */
extern ZEND_API bool (*zend_accel_stored_script)(zend_file_handle *file_handle, zend_string **bytes, zend_long *revision);
extern ZEND_API bool zend_accel_keeps_own;

END_EXTERN_C()

#endif /* ZEND_ACCELERATOR_API_H */
