// Sample the engine from a separate process. The allocator flag must be set before exec.
#include <errno.h>
#include <libproc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 4) return 2;
    FILE *log = fopen(argv[1], "w");
    if (!log) { perror("fopen"); return 2; }
    pid_t pid = fork();
    if (pid < 0) { perror("fork"); return 2; }
    if (pid == 0) {
        fclose(log);
        int err = !strcmp(argv[2], "default") ? unsetenv("MallocLargeCache")
                                              : setenv("MallocLargeCache", argv[2], 1);
        if (err) { perror("MallocLargeCache"); _exit(2); }
        execv(argv[3], argv + 3);
        perror("execv");
        _exit(127);
    }
    int status;
    fprintf(log, "epoch_us,footprint,peak\n");
    for (;;) {
        pid_t ret = waitpid(pid, &status, WNOHANG);
        if (ret == pid) break;
        if (ret < 0) {
            if (errno == EINTR) continue;
            perror("waitpid");
            return 2;
        }
        struct rusage_info_v4 info = {0};
        if (proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&info) == 0) {
            fprintf(log, "%llu,%llu,%llu\n", clock_gettime_nsec_np(CLOCK_REALTIME)/1000,
                    info.ri_phys_footprint, info.ri_lifetime_max_phys_footprint);
        }
        usleep(5000);
    }
    fclose(log);
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
