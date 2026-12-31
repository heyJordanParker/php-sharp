/* musl's `fprintf` in a native program. libunwind alone calls it there, to say why it ends a program whose stack it
 * can't read, and its reasons stand in the formats themselves. So it writes the format as it is, and no program links
 * the printer of every number C knows. */

#include <stdio.h>
#include <string.h>
#include <unistd.h>

int fprintf(FILE *restrict file, const char *restrict format, ...) {
    size_t length = strlen(format);

    return (int) write(file == stdout ? STDOUT_FILENO : STDERR_FILENO, format, length);
}
