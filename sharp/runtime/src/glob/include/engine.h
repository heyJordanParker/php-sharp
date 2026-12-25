#define PHP_H
#define ZEND_STREAM_H

#include <stddef.h>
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
