#pragma once
#include <libc.h>

struct stat {
  int st_mode;
};

#define S_ISDIR(mode) (((mode) & 0170000) == 0040000)
#define S_ISLNK(mode) (((mode) & 0170000) == 0120000)

int stat(const char *path, struct stat *stat);
int lstat(const char *path, struct stat *stat);
