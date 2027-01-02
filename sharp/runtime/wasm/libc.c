// The functions of C's library that the C the runtime compiles calls, for a program in WebAssembly.
#include "include/libc.h"

int errno;

void *sharp_allocate(size_t size);
void sharp_free(void *memory, size_t size);
double sharp_read_number(const char *text, size_t length);

// The runtime's memory is given back with its size, which stands before what C is given.
typedef struct {
  _Alignas(16) size_t size;
} Before;

void *malloc(size_t size) {
  if (size > PTRDIFF_MAX - sizeof(Before)) return NULL;
  Before *memory = sharp_allocate(size + sizeof(Before));
  memory->size = size + sizeof(Before);
  return memory + 1;
}

void free(void *memory) {
  if (memory) {
    Before *before = (Before *)memory - 1;
    sharp_free(before, before->size);
  }
}

void *calloc(size_t count, size_t size) {
  size_t whole;
  if (__builtin_mul_overflow(count, size, &whole)) return NULL;
  void *memory = malloc(whole);
  return memory ? memset(memory, 0, whole) : NULL;
}

void *realloc(void *memory, size_t size) {
  void *more = malloc(size);
  if (memory && more) {
    size_t held = ((Before *)memory - 1)->size - sizeof(Before);
    memcpy(more, memory, held < size ? held : size);
    free(memory);
  }
  return more;
}

_Noreturn void abort(void) { __builtin_trap(); }

void explicit_bzero(void *memory, size_t size) {
  memset(memory, 0, size);
  __asm__ volatile("" : : "r"(memory) : "memory");
}

void *memchr(const void *memory, int byte, size_t size) {
  for (const unsigned char *at = memory; size--; at++)
    if (*at == (unsigned char)byte) return (void *)at;
  return NULL;
}

int isupper(int letter) { return (unsigned)letter - 'A' < 26; }
int islower(int letter) { return (unsigned)letter - 'a' < 26; }
int isalpha(int letter) { return ((unsigned)letter | 32) - 'a' < 26; }
int isdigit(int letter) { return (unsigned)letter - '0' < 10; }
int isalnum(int letter) { return isalpha(letter) || isdigit(letter); }
int isxdigit(int letter) { return isdigit(letter) || ((unsigned)letter | 32) - 'a' < 6; }
int isblank(int letter) { return letter == ' ' || letter == '\t'; }
int isspace(int letter) { return letter == ' ' || (unsigned)letter - '\t' < 5; }
int isprint(int letter) { return (unsigned)letter - 0x20 < 0x5f; }
int isgraph(int letter) { return (unsigned)letter - 0x21 < 0x5e; }
int ispunct(int letter) { return isgraph(letter) && !isalnum(letter); }
int iscntrl(int letter) { return (unsigned)letter < 0x20 || letter == 0x7f; }
int tolower(int letter) { return isupper(letter) ? letter | 32 : letter; }
int toupper(int letter) { return islower(letter) ? letter & 0x5f : letter; }

int strncmp(const char *first, const char *second, size_t most) {
  for (; most; first++, second++, most--) {
    if (*first != *second) return (unsigned char)*first - (unsigned char)*second;
    if (!*first) break;
  }
  return 0;
}

int strcmp(const char *first, const char *second) { return strncmp(first, second, SIZE_MAX); }

int strncasecmp(const char *first, const char *second, size_t most) {
  for (; most; first++, second++, most--) {
    int one = tolower((unsigned char)*first), other = tolower((unsigned char)*second);
    if (one != other) return one - other;
    if (!one) break;
  }
  return 0;
}

int strcasecmp(const char *first, const char *second) { return strncasecmp(first, second, SIZE_MAX); }

char *strcpy(char *restrict to, const char *restrict from) { return memcpy(to, from, strlen(from) + 1); }

char *strncpy(char *restrict to, const char *restrict from, size_t most) {
  size_t at = 0;
  for (; at < most && from[at]; at++) to[at] = from[at];
  memset(to + at, 0, most - at);
  return to;
}

size_t strnlen(const char *text, size_t most) {
  const char *end = memchr(text, 0, most);
  return end ? (size_t)(end - text) : most;
}

size_t strlcpy(char *restrict to, const char *restrict from, size_t room) {
  size_t length = strlen(from);
  if (room) {
    size_t held = length < room ? length : room - 1;
    memcpy(to, from, held);
    to[held] = 0;
  }
  return length;
}

size_t strcspn(const char *text, const char *of) {
  size_t length = 0;
  for (; text[length]; length++)
    for (const char *one = of; *one; one++)
      if (text[length] == *one) return length;
  return length;
}

char *strndup(const char *text, size_t most) {
  size_t length = 0;
  while (length < most && text[length]) length++;
  char *copy = malloc(length + 1);
  if (!copy) return NULL;
  copy[length] = 0;
  return memcpy(copy, text, length);
}

char *strdup(const char *text) { return strndup(text, SIZE_MAX); }

// The number the text starts with, whose digits go up to `most` for one with no sign and `least` for one with a minus.
static unsigned long long read(const char *text, char **end, int base, unsigned long long most, unsigned long long least) {
  const char *at = text;
  while (isspace((unsigned char)*at)) at++;
  bool minus = *at == '-';
  if (*at == '-' || *at == '+') at++;
  if ((base == 0 || base == 16) && *at == '0' && (at[1] | 32) == 'x' && isxdigit((unsigned char)at[2])) {
    at += 2;
    base = 16;
  } else if (base == 0) {
    base = *at == '0' ? 8 : 10;
  }
  unsigned long long number = 0, bound = minus ? least : most;
  bool any = false, past = false;
  for (;; at++) {
    int letter = (unsigned char)*at, digit = isdigit(letter) ? letter - '0' : isalpha(letter) ? (letter | 32) - 'a' + 10 : 36;
    if (digit >= base) break;
    any = true;
    past = past || __builtin_mul_overflow(number, (unsigned long long)base, &number) ||
           __builtin_add_overflow(number, (unsigned long long)digit, &number) || number > bound;
  }
  if (end) *end = (char *)(any ? at : text);
  if (past) {
    errno = ERANGE;
    return minus && least > most ? -least : bound;
  }
  return minus ? -number : number;
}

long strtol(const char *text, char **end, int base) { return read(text, end, base, LONG_MAX, LONG_MAX + 1ull); }
unsigned long strtoul(const char *text, char **end, int base) { return read(text, end, base, ULONG_MAX, ULONG_MAX); }
long long strtoll(const char *text, char **end, int base) { return read(text, end, base, LLONG_MAX, LLONG_MAX + 1ull); }

double strtod(const char *text, char **end) {
  const char *from = text;
  while (isspace((unsigned char)*from)) from++;
  const char *at = from + (*from == '-' || *from == '+'), *digits = at;
  while (isdigit((unsigned char)*at)) at++;
  size_t count = at - digits;
  if (*at == '.') {
    digits = ++at;
    while (isdigit((unsigned char)*at)) at++;
    count += at - digits;
  }
  if (count && (*at | 32) == 'e') {
    const char *power = at + 1 + (at[1] == '-' || at[1] == '+');
    if (isdigit((unsigned char)*power)) {
      while (isdigit((unsigned char)*power)) power++;
      at = power;
    }
  }
  if (end) *end = (char *)(count ? at : text);
  return count ? sharp_read_number(from, at - from) : 0;
}

// What the C here asks of `printf`: %s, %c, %d, %i, %u, %x and %%, each with a width, zeros, a precision and a length.
int vsnprintf(char *to, size_t room, const char *format, va_list arguments) {
  size_t length = 0;
#define PUT(byte)                                \
  do {                                           \
    if (length + 1 < room) to[length] = (byte);  \
    length++;                                    \
  } while (0)
  for (; *format; format++) {
    if (*format != '%') {
      PUT(*format);
      continue;
    }
    bool zeros = *++format == '0';
    int width = 0, most = -1, size = 4;
    for (; isdigit((unsigned char)*format); format++) width = width * 10 + *format - '0';
    if (*format == '.') {
      most = 0;
      if (*++format == '*') {
        most = va_arg(arguments, int);
        format++;
      }
      for (; isdigit((unsigned char)*format); format++) most = most * 10 + *format - '0';
    }
    for (; *format == 'l' || *format == 'z'; format++) size = *format == 'l' && format[-1] == 'l' ? 8 : 4;
    char held[24], *from = held + sizeof held, *last = from;
    switch (*format) {
      case 's': {
        from = va_arg(arguments, char *);
        for (last = from; (most < 0 || last - from < most) && *last;) last++;
        break;
      }
      case 'c': *--from = va_arg(arguments, int); break;
      case '%': *--from = '%'; break;
      case 'd':
      case 'i':
      case 'u':
      case 'x': {
        bool is_signed = *format == 'd' || *format == 'i';
        unsigned long long number = size == 8 ? va_arg(arguments, unsigned long long)
                                    : is_signed ? (unsigned long long)(long long)va_arg(arguments, int)
                                                : va_arg(arguments, unsigned);
        bool minus = is_signed && (long long)number < 0;
        if (minus) number = -number;
        unsigned base = *format == 'x' ? 16 : 10;
        do *--from = "0123456789abcdef"[number % base];
        while (number /= base);
        if (minus && zeros) {
          PUT('-');
          width--;
        } else if (minus) {
          *--from = '-';
        }
        break;
      }
      // A format nothing here asks for.
      default: abort();
    }
    for (; width > last - from; width--) PUT(zeros ? '0' : ' ');
    for (; from < last; from++) PUT(*from);
  }
  if (room) to[length < room ? length : room - 1] = 0;
  return length;
}

int snprintf(char *to, size_t room, const char *format, ...) {
  va_list arguments;
  va_start(arguments, format);
  int length = vsnprintf(to, room, format, arguments);
  va_end(arguments);
  return length;
}
