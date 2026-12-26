#define PHP_H
#define ZEND_STREAM_H

#ifdef __APPLE__
#define __STDC_WANT_LIB_EXT1__ 1
#endif
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/param.h>
#include <sys/stat.h>
#include <sys/types.h>

#define PHPAPI
#define BEGIN_EXTERN_C()
#define END_EXTERN_C()

typedef struct stat zend_stat_t;

#ifdef __linux__
#define HAVE_REALLOCARRAY 1
#endif
#define DEFAULT_SLASH '/'
#define IS_SLASH(c) ((c) == '/')
#define php_sys_stat stat
#define php_sys_lstat lstat
#define zend_strnlen strnlen
#define zend_mempcpy __builtin_mempcpy
#define ZEND_STRTOUL strtoul
#ifdef __APPLE__
#define ZEND_SECURE_ZERO(memory, size) memset_s((memory), (size), 0, (size))
#else
#define ZEND_SECURE_ZERO explicit_bzero
#endif

typedef unsigned long zend_ulong;

#define ZEND_NONSTRING
#define ZEND_TLS static __thread
#define ZEND_SET_ALIGNED(bytes, declared) declared __attribute__((aligned(bytes)))
#define ALLOCA_FLAG(name) int name = 0;
#define SET_ALLOCA_FLAG(name) (name) = 1
#define do_alloca(size, name) ((void) (name), __builtin_alloca(size))
#define free_alloca(memory, name) ((void) (memory))
