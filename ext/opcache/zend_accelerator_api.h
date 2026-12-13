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

/* A file compiled into the bytes opcache's file cache would hold for it, and those bytes declared and given as the file's
 * main op array, in memory the process owns, whether or not opcache started. */
ZEND_API zend_string *zend_accel_compile_to_string(zend_file_handle *file_handle);
ZEND_API zend_op_array *zend_accel_load_from_string(const zend_string *bytes);

END_EXTERN_C()

#endif /* ZEND_ACCELERATOR_API_H */
