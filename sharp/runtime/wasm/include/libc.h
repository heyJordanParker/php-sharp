// The C library of a program in WebAssembly, for the C of PHP's that the runtime compiles. wasm/libc.c holds the
// functions the runtime calls, and Rust's own library those of memory and numbers.
#pragma once
#include <limits.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef long ssize_t;
typedef long off_t;
typedef long long time_t;
typedef long suseconds_t;
typedef unsigned short u_short;
typedef struct FILE FILE;

#define PATH_MAX 4096
#define ARG_MAX 131072
#define SSIZE_MAX LONG_MAX

struct timeval {
  time_t tv_sec;
  suseconds_t tv_usec;
};

struct tm {
  int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst;
  long tm_gmtoff;
  const char *tm_zone;
};

extern int errno;
#define ERANGE 34
#define EINVAL 22
#define ENOMEM 12
#define ENOENT 2

#define stdout ((FILE *)1)
#define stderr ((FILE *)2)
#define assert(holds) ((holds) ? (void)0 : abort())
#define isnan __builtin_isnan
#define isinf __builtin_isinf
#define isfinite __builtin_isfinite
#define INFINITY __builtin_inf()
#define NAN __builtin_nan("")
#define HUGE_VAL __builtin_inf()
#define M_PI 3.14159265358979323846
#define alloca __builtin_alloca
#define PRId32 "d"
#define PRIi32 "i"
#define PRIu32 "u"
#define PRIx32 "x"
#define PRId64 "lld"
#define PRIi64 "lli"
#define PRIu64 "llu"
#define PRIx64 "llx"

void *malloc(size_t size);
void *calloc(size_t count, size_t size);
void *realloc(void *memory, size_t size);
void free(void *memory);
_Noreturn void abort(void);
_Noreturn void exit(int code);
char *getenv(const char *name);
int abs(int number);
long labs(long number);
long long llabs(long long number);
int atoi(const char *text);
long atol(const char *text);
long strtol(const char *text, char **end, int base);
unsigned long strtoul(const char *text, char **end, int base);
long long strtoll(const char *text, char **end, int base);
unsigned long long strtoull(const char *text, char **end, int base);
double strtod(const char *text, char **end);
void qsort(void *base, size_t count, size_t size, int (*compare)(const void *, const void *));
void *bsearch(const void *key, const void *base, size_t count, size_t size, int (*compare)(const void *, const void *));

void *memcpy(void *restrict to, const void *restrict from, size_t size);
void *memmove(void *to, const void *from, size_t size);
void *memset(void *to, int byte, size_t size);
int memcmp(const void *first, const void *second, size_t size);
void explicit_bzero(void *memory, size_t size);
void *memchr(const void *memory, int byte, size_t size);
size_t strlen(const char *text);
size_t strnlen(const char *text, size_t most);
int strcmp(const char *first, const char *second);
int strncmp(const char *first, const char *second, size_t most);
int strcasecmp(const char *first, const char *second);
int strncasecmp(const char *first, const char *second, size_t most);
char *strchr(const char *text, int byte);
char *strrchr(const char *text, int byte);
char *strstr(const char *text, const char *part);
char *strcpy(char *restrict to, const char *restrict from);
char *strncpy(char *restrict to, const char *restrict from, size_t most);
size_t strlcpy(char *restrict to, const char *restrict from, size_t room);
char *strcat(char *restrict to, const char *restrict from);
char *strdup(const char *text);
char *strndup(const char *text, size_t most);
size_t strspn(const char *text, const char *of);
size_t strcspn(const char *text, const char *of);
char *strerror(int code);

int isalpha(int letter);
int isdigit(int letter);
int isalnum(int letter);
int isblank(int letter);
int isspace(int letter);
int isupper(int letter);
int islower(int letter);
int isxdigit(int letter);
int ispunct(int letter);
int isprint(int letter);
int isgraph(int letter);
int iscntrl(int letter);
int tolower(int letter);
int toupper(int letter);

int printf(const char *format, ...);
int fprintf(FILE *stream, const char *format, ...);
int snprintf(char *to, size_t room, const char *format, ...);
int sprintf(char *to, const char *format, ...);
int vsnprintf(char *to, size_t room, const char *format, va_list arguments);

double floor(double number);
double ceil(double number);
double round(double number);
double trunc(double number);
double fabs(double number);
double fmod(double number, double by);
double pow(double base, double exponent);
double sqrt(double number);
double sin(double angle);
double cos(double angle);
double tan(double angle);
double asin(double number);
double acos(double number);
double atan(double number);
double atan2(double y, double x);
double log10(double number);
double log(double number);
double exp(double number);
double modf(double number, double *whole);

time_t time(time_t *held);
int gettimeofday(struct timeval *now, void *zone);
struct tm *gmtime_r(const time_t *held, struct tm *read);
