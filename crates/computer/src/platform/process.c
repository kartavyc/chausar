#include <libproc.h>
#include <stdint.h>

// Use the SDK's layout for proc_bsdinfo. No display or app access.
uint64_t chausar_process_start(int32_t pid) {
    struct proc_bsdinfo info;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info)) != sizeof(info))
        return 0;
    return info.pbi_start_tvsec * 1000000ULL + info.pbi_start_tvusec;
}
