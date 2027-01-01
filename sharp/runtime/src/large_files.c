/* glibc's names for the calls that take a large file's offsets, which musl has under their plain names alone. SQLite's
 * archive was compiled for glibc, and both lay out what these take in the same way on a 64-bit processor. */

#include <fcntl.h>
#include <stdarg.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

int open64(const char *path, int flags, ...) {
    va_list rest;
    va_start(rest, flags);
    mode_t mode = va_arg(rest, mode_t);
    va_end(rest);
    return open(path, flags, mode);
}

int fcntl64(int file, int command, ...) {
    va_list rest;
    va_start(rest, command);
    void *argument = va_arg(rest, void *);
    va_end(rest);
    return fcntl(file, command, argument);
}

int stat64(const char *path, void *into) {
    return stat(path, into);
}

int lstat64(const char *path, void *into) {
    return lstat(path, into);
}

int fstat64(int file, void *into) {
    return fstat(file, into);
}

int ftruncate64(int file, off_t length) {
    return ftruncate(file, length);
}

ssize_t pread64(int file, void *into, size_t count, off_t at) {
    return pread(file, into, count, at);
}

ssize_t pwrite64(int file, const void *from, size_t count, off_t at) {
    return pwrite(file, from, count, at);
}

void *mmap64(void *near, size_t length, int protection, int flags, int file, off_t at) {
    return mmap(near, length, protection, flags, file, at);
}
