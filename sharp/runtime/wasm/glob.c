// What main/php_glob.c calls of a system to read folders, over the host's files, for a program in WebAssembly.
#include <dirent.h>
#include <sys/stat.h>

// The runtime's: the names in a folder, each with a NUL after it, in memory `sharp_free` takes back, or null where it
// cannot be read.
char *sharp_folder_names(const char *path, size_t *size);
void sharp_free(void *memory, size_t size);
// The runtime's: the mode of what is at the path, a link itself where `link` says so, or -1 where nothing is.
int sharp_path_mode(const char *path, bool link);
// The runtime's: what the environment variable holds, until the next call, or null.
char *sharp_c_variable(const char *name);

struct DIR {
  char *names;
  size_t size, at;
  struct dirent entry;
};

DIR *opendir(const char *path) {
  size_t size = 0;
  char *names = sharp_folder_names(path, &size);
  if (!names) return NULL;
  DIR *folder = malloc(sizeof(DIR));
  folder->names = names;
  folder->size = size;
  folder->at = 0;
  return folder;
}

struct dirent *readdir(DIR *folder) {
  if (folder->at >= folder->size) return NULL;
  folder->entry.d_name = folder->names + folder->at;
  folder->at += strlen(folder->entry.d_name) + 1;
  return &folder->entry;
}

int closedir(DIR *folder) {
  sharp_free(folder->names, folder->size);
  free(folder);
  return 0;
}

static int told(int mode, struct stat *stat) {
  stat->st_mode = mode;
  return mode < 0 ? -1 : 0;
}

int stat(const char *path, struct stat *stat) { return told(sharp_path_mode(path, false), stat); }
int lstat(const char *path, struct stat *stat) { return told(sharp_path_mode(path, true), stat); }

char *getenv(const char *name) { return sharp_c_variable(name); }

static void swap(char *one, char *other, size_t size) {
  for (; size--; one++, other++) {
    char held = *one;
    *one = *other;
    *other = held;
  }
}

// Heapsort: it takes no memory, and no order of the names makes it slow.
void qsort(void *base, size_t count, size_t size, int (*compare)(const void *, const void *)) {
  char *at = base;
  for (size_t start = count / 2, end = count; end > 1;) {
    if (start > 0) {
      start--;
    } else {
      end--;
      swap(at, at + end * size, size);
    }
    for (size_t root = start, child; (child = 2 * root + 1) < end; root = child) {
      if (child + 1 < end && compare(at + child * size, at + (child + 1) * size) < 0) child++;
      if (compare(at + root * size, at + child * size) >= 0) break;
      swap(at + root * size, at + child * size, size);
    }
  }
}
