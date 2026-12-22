/* Tests only: moves the wall clock of a program ahead by the number of
 * milliseconds in the file $BHRAM_CLOCK, which may change at any time.
 * Seven days of a new offline account then pass in a moment, for the nodes
 * and the wallets alike. Durations (the monotonic clock) stay true. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static volatile int64_t *ahead;
__attribute__((constructor)) static void start(void) {
    const char *f = getenv("BHRAM_CLOCK");
    int d = f ? open(f, O_RDONLY | O_CLOEXEC) : -1;
    if (d < 0) return;
    void *m = mmap(0, 8, PROT_READ, MAP_SHARED, d, 0);
    if (m != MAP_FAILED) ahead = m;
    close(d);
}
int clock_gettime(clockid_t c, struct timespec *t) {
    int r = (int)syscall(SYS_clock_gettime, c, t);
    if (r == 0 && c == CLOCK_REALTIME && ahead) {
        int64_t ms = *ahead;
        t->tv_sec += ms / 1000;
        t->tv_nsec += (ms % 1000) * 1000000;
        if (t->tv_nsec >= 1000000000) { t->tv_nsec -= 1000000000; t->tv_sec++; }
    }
    return r;
}
