// A module's host has no list of users.
#pragma once
#include <libc.h>

struct passwd {
  char *pw_dir;
};

#define getpwuid_r(user, held, text, size, found) (*(found) = NULL)
#define getpwnam_r(name, held, text, size, found) (*(found) = NULL)
