#pragma once
#include <libc.h>

typedef struct DIR DIR;

struct dirent {
  char *d_name;
};

DIR *opendir(const char *path);
struct dirent *readdir(DIR *folder);
int closedir(DIR *folder);
