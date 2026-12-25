/* Lean records each library a saved closure points into by the name the system gives it, and reads the file back only in
   a process that has a library of that name. macOS names a program by the path it started from, so the saved library
   would load from the folder it was built in alone. Linux names the program "", and this does the same: the Lean runtime
   is linked into this program, so its calls bind to this definition. */
#ifdef __APPLE__

struct mach_header {
    unsigned int magic;
    int cputype;
    int cpusubtype;
    unsigned int filetype;
};

#define MH_EXECUTE 2
#define RTLD_NEXT ((void *)-1)

extern const struct mach_header *_dyld_get_image_header(unsigned int index);
extern void *dlsym(void *handle, const char *symbol);

const char *_dyld_get_image_name(unsigned int index) {
    const struct mach_header *header = _dyld_get_image_header(index);
    if (header && header->filetype == MH_EXECUTE) {
        return "";
    }
    const char *(*system_name)(unsigned int) = (const char *(*)(unsigned int))dlsym(RTLD_NEXT, "_dyld_get_image_name");

    return system_name(index);
}

#endif
