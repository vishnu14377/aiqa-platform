/* memtime: run a command, then write "<wall seconds> <user s> <sys s> <peak RSS KB>" to $MEMTIME_OUT.
 * A tiny C parent, so the child's peak RSS is its own (a fork of the Python benchmark script would
 * start the count at the script's own ~16 MB). Built by bench.py with `cc -O2`. */
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: memtime cmd...\n"); return 2; }
    struct timespec t0, t1;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    pid_t pid = fork();
    if (pid == 0) { execvp(argv[1], argv + 1); perror("exec"); _exit(127); }
    int status = 0; struct rusage ru;
    wait4(pid, &status, 0, &ru);
    clock_gettime(CLOCK_MONOTONIC, &t1);
    const char *out = getenv("MEMTIME_OUT");
    if (out) {
        FILE *f = fopen(out, "w");
        if (f) {
            fprintf(f, "%.6f %.6f %.6f %ld\n", (t1.tv_sec - t0.tv_sec) + (t1.tv_nsec - t0.tv_nsec) / 1e9,
                    ru.ru_utime.tv_sec + ru.ru_utime.tv_usec / 1e6, ru.ru_stime.tv_sec + ru.ru_stime.tv_usec / 1e6, ru.ru_maxrss);
            fclose(f);
        }
    }
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
