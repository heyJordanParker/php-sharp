#define PHP_H
#define ZEND_STREAM_H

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

#define HAVE_REALLOCARRAY 1
#define DEFAULT_SLASH '/'
#define IS_SLASH(c) ((c) == '/')
#define php_sys_stat stat
#define php_sys_lstat lstat
#define zend_strnlen strnlen
#define zend_mempcpy __builtin_mempcpy
#define ZEND_STRTOUL strtoul
#define ZEND_SECURE_ZERO explicit_bzero

typedef unsigned long zend_ulong;

#define ZEND_NONSTRING
#define ZEND_TLS static __thread
#define ZEND_SET_ALIGNED(bytes, declared) declared __attribute__((aligned(bytes)))
#define ALLOCA_FLAG(name) int name = 0;
#define SET_ALLOCA_FLAG(name) (name) = 1
#define do_alloca(size, name) ((void) (name), __builtin_alloca(size))
#define free_alloca(memory, name) ((void) (memory))
