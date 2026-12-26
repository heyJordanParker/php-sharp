/* The processor time of the calling thread, which Lean gives no way to read. The toolchain ships no C headers, so the
   declarations of the system's `<time.h>` stand here. */
struct timespec {
    long tv_sec;
    long tv_nsec;
};

extern int clock_gettime(int clock, struct timespec *time);

#ifdef __APPLE__
#define THREAD_CPUTIME 16
#else
#define THREAD_CPUTIME 3
#endif

unsigned long long sharp_thread_time(void) {
    struct timespec used;
    clock_gettime(THREAD_CPUTIME, &used);

    return (unsigned long long)used.tv_sec * 1000000000 + (unsigned long long)used.tv_nsec;
}
