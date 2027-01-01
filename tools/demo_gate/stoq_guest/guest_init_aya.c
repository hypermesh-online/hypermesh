// Isolated PID 1 verifier for production Rust Aya XDP qualification inside KVM.
#define _GNU_SOURCE
#include <bpf/bpf.h>
#include <bpf/libbpf.h>
#include <errno.h>
#include <grp.h>
#include <linux/capability.h>
#include <linux/if_link.h>
#include <linux/types.h>
#include <net/if.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/reboot.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include "../../../hypermesh-ebpf/programs/hm_binding.h"

#define QUAL_UID 65534 /* fixed unprivileged guest identity, independent of the host user */

static int mount_req(const char *s, const char *d, const char *t, int busy) {
    return mount(s, d, t, 0, NULL) == 0 ? 0 : ((busy && errno == EBUSY) ? 0 : -errno);
}

static int loopback_up(void) {
    struct ifreq iface = {0};
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd < 0) return -errno;
    strcpy(iface.ifr_name, "lo");
    int rc = ioctl(fd, SIOCGIFFLAGS, &iface);
    if (!rc) { iface.ifr_flags |= IFF_UP; rc = ioctl(fd, SIOCSIFFLAGS, &iface); }
    int res = rc ? -errno : 0;
    close(fd);
    return res;
}

static int read_line(int fd, char *line, size_t size) {
    size_t used = 0;
    while (used + 1 < size) {
        struct pollfd pfd = { .fd = fd, .events = POLLIN };
        int ready = poll(&pfd, 1, 20000);
        if (ready < 0 && errno == EINTR) continue;
        if (ready <= 0) return ready ? -errno : -ETIMEDOUT;
        char c;
        ssize_t got = read(fd, &c, 1);
        if (got <= 0) return got ? -errno : (used ? -EPIPE : 0);
        line[used++] = c;
        if (c == '\n') break;
    }
    line[used] = '\0';
    return used + 1 == size && line[used - 1] != '\n' ? -E2BIG : (int)used;
}

static int verify_stage_xdp(unsigned int ifidx, __u32 expect_id, int phase) {
    __u32 queried = 0;
    int rc = bpf_xdp_query_id((int)ifidx, XDP_FLAGS_SKB_MODE, &queried);
    printf("GUEST: stage_query phase=%d rc=%d id=%u expect=%u\n", phase, rc, queried, expect_id);
    return rc ? rc : (queried == expect_id ? 0 : -EIO);
}

static int process_stages(int from_child, int to_child, unsigned int lo_ifindex) {
    static const char *const exact[6] = {
        NULL, "STOQ_STAGE:ON_HANDSHAKE\n", "STOQ_STAGE:ON_PAYLOAD\n",
        "STOQ_STAGE:OFF_HANDSHAKE\n", "STOQ_STAGE:OFF_PAYLOAD\n", "STOQ_STAGE:DETACHED\n",
    };
    char line[1024];
    int phase = 0, neg = 0, att = 0, on = 0, off = 0, nctrl = 0, diso = 0, pass = 0;
    __u32 rust_id = 0;
    for (;;) {
        int rrc = read_line(from_child, line, sizeof(line));
        if (rrc <= 0) { if (rrc < 0) return rrc; break; }
        printf("GUEST: child %s", line);
        if (!strcmp(line, "QUAL_FAIL_CLOSED_NEG:PASS\n")) neg = 1;
        else if (!strncmp(line, "QUAL_ATTACH:prog_id=", 20)) att = 1;
        else if (!strncmp(line, "STOQ_ROUNDTRIP:ON:", 18)) on = 1;
        else if (!strncmp(line, "STOQ_ROUNDTRIP:OFF:", 19)) off = 1;
        else if (!strcmp(line, "QUAL_NEG_CONTROL:PASS\n")) nctrl = 1;
        else if (!strcmp(line, "QUAL_DETACH_ISOLATION:PASS\n")) diso = 1;
        else if (!strcmp(line, "STOQ_RESULT:PASS\n")) pass = 1;
        if (strncmp(line, "STOQ_STAGE:", 11) != 0) continue;
        if (phase >= 6) return -EPROTO;
        if (phase == 0) {
            unsigned int pid = 0, pif = 0;
            char chk[64];
            if (!neg || !att || sscanf(line, "STOQ_STAGE:ATTACHED:%u:%u", &pid, &pif) != 2)
                return -EPROTO;
            snprintf(chk, sizeof(chk), "STOQ_STAGE:ATTACHED:%u:%u\n", pid, pif);
            if (strcmp(line, chk) != 0 || pid == 0 || pif != lo_ifindex) return -EPROTO;
            __u32 q = 0;
            int rc = bpf_xdp_query_id((int)lo_ifindex, XDP_FLAGS_SKB_MODE, &q);
            printf("GUEST: attached_query=%d attached_id=%u rust_id=%u ifindex=%u\n", rc, q, pid, pif);
            if (rc || q != pid || pif != lo_ifindex) return rc ? rc : -EIO;
            rust_id = pid;
        } else {
            if (strcmp(line, exact[phase]) != 0) return -EPROTO;
            if ((phase == 2 && !on) || (phase == 4 && !off)) return -EPROTO;
            if (phase <= 4) {
                int rc = verify_stage_xdp(lo_ifindex, rust_id, phase);
                if (rc) return rc;
            } else {
                if (!nctrl || !diso) return -EPROTO;
                __u32 post_id = 999;
                int rc = bpf_xdp_query_id((int)lo_ifindex, XDP_FLAGS_SKB_MODE, &post_id);
                printf("GUEST: detach_verify post_query=%d post_id=%u\n", rc, post_id);
                if (rc || post_id != 0) return rc ? rc : -EIO;
            }
        }
        if (write(to_child, "+", 1) != 1) return -EPIPE;
        phase++;
    }
    printf("GUEST: stages=%d child_pass=%d neg=%d attach=%d on=%d off=%d neg_ctrl=%d detach_iso=%d\n",
           phase, pass, neg, att, on, off, nctrl, diso);
    return (phase == 6 && pass && neg && att && on && off && nctrl && diso) ? 0 : -ENODATA;
}

/* Out-of-band: detach every XDP link on `lo` through the kernel, never through the child. */
static int detach_oob(unsigned int lo) {
    __u32 id = 0;
    int detached = 0;
    while (!bpf_link_get_next_id(id, &id)) {
        struct bpf_link_info info = {0};
        __u32 len = sizeof(info);
        int fd = bpf_link_get_fd_by_id(id);
        if (fd < 0) continue;
        if (!bpf_link_get_info_by_fd(fd, &info, &len) && info.type == BPF_LINK_TYPE_XDP && info.xdp.ifindex == lo)
            detached += !bpf_link_detach(fd);
        close(fd);
    }
    return detached;
}

/* Child side: become QUAL_UID holding exactly `caps` as bounding, permitted, effective,
 * inheritable and ambient sets, with no_new_privs as the shipped unit sets it. */
static int drop_privileges(unsigned long long caps) {
    struct __user_cap_header_struct h = { _LINUX_CAPABILITY_VERSION_3, 0 };
    struct __user_cap_data_struct d[2] = {0};
    for (int c = 0; c <= CAP_LAST_CAP; c++)
        if (!((caps >> c) & 1) && prctl(PR_CAPBSET_DROP, c, 0, 0, 0)) return -errno;
    if (prctl(PR_SET_KEEPCAPS, 1, 0, 0, 0) || setgroups(0, NULL) ||
        setresgid(QUAL_UID, QUAL_UID, QUAL_UID) || setresuid(QUAL_UID, QUAL_UID, QUAL_UID)) return -errno;
    for (int i = 0; i < 2; i++) d[i].effective = d[i].permitted = d[i].inheritable = (__u32)(caps >> (32 * i));
    if (syscall(SYS_capset, &h, d)) return -errno;
    for (int c = 0; c <= CAP_LAST_CAP; c++)
        if (((caps >> c) & 1) && prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_RAISE, c, 0, 0)) return -errno;
    return prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ? -errno : 0;
}

/* The running child, read by this root witness: QUAL_UID and exactly `caps` in all five sets. */
static int check_child_caps(pid_t child, unsigned long long caps) {
    char path[64], line[256];
    int uid = 0, sets = 0;
    snprintf(path, sizeof(path), "/proc/%d/status", (int)child);
    FILE *f = fopen(path, "r");
    if (!f) return -errno;
    while (fgets(line, sizeof(line), f)) {
        unsigned int r = 0, e = 0, s = 0, fs = 0;
        unsigned long long v = 0;
        if (sscanf(line, "Uid: %u %u %u %u", &r, &e, &s, &fs) == 4) uid = r == QUAL_UID && e == r && s == r && fs == r;
        else if (sscanf(line, "Cap%*[A-Za-z]: %llx", &v) == 1) sets += v == caps;
        else if (strncmp(line, "NoNewPrivs:", 11)) continue;
        printf("GUEST: child_status %s", line);
    }
    fclose(f);
    printf("GUEST: child_caps uid_ok=%d sets_equal=%d/5 mask=%llx\n", uid, sets, caps);
    return uid && sets == 5 ? 0 : -EPERM;
}

/* hm_binding_map of program `prog`, opened through the kernel by id (root only). */
static int binding_map_fd(__u32 prog) {
    __u32 ids[64] = {0}, len = sizeof(struct bpf_prog_info);
    struct bpf_prog_info info = { .nr_map_ids = 64, .map_ids = (__u64)(unsigned long)ids };
    int pfd = bpf_prog_get_fd_by_id(prog), found = -ENOENT;
    if (pfd < 0) return pfd;
    int rc = bpf_prog_get_info_by_fd(pfd, &info, &len);
    close(pfd);
    for (__u32 i = 0; !rc && found < 0 && i < info.nr_map_ids && i < 64; i++) {
        struct bpf_map_info m = {0};
        __u32 mlen = sizeof(m);
        int fd = bpf_map_get_fd_by_id(ids[i]);
        if (fd >= 0 && !bpf_map_get_info_by_fd(fd, &m, &mlen) && !strcmp(m.name, HM_MAP_BINDING)) found = fd;
        else if (fd >= 0) close(fd);
    }
    return rc ? rc : found;
}

/* Session 0xF1 witness: 'F' writes an entry the child never wrote, then the kernel must hold the
 * child's three plus that one; 'S' (after revoke_session) the kernel must hold none. */
static int session_witness(__u32 prog, char stage) {
    struct timespec t = { 0 }; /* CLOCK_MONOTONIC, as bpf_ktime_get_ns(): the entry authorizes for an hour */
    clock_gettime(CLOCK_MONOTONIC, &t);
    const struct hm_binding_value y = { .epoch = 11, .re = 3, .im = -4, .deadline = (t.tv_sec + 3600) * 1000000000ULL };
    struct hm_binding_key key = { .direction = 1 }, cur, next;
    int fd = binding_map_fd(prog), held = 0, rc = 0;
    if (fd < 0) return fd;
    memset(key.session_id, 0xF1, sizeof(key.session_id));
    memset(key.commitment, 0xC8, sizeof(key.commitment));
    if (stage == 'F') rc = bpf_map_update_elem(fd, &key, &y, BPF_NOEXIST);
    for (void *at = NULL; !rc && !bpf_map_get_next_key(fd, at, &next); at = &cur)
        cur = next, held += !memcmp(next.session_id, key.session_id, sizeof(key.session_id));
    close(fd);
    printf("GUEST: witness=%c write=%d session_entries=%d\n", stage, rc, held);
    return rc ? rc : (held == (stage == 'F' ? 4 : 0) ? 0 : -EEXIST);
}

struct admission { pid_t child; unsigned long long caps; unsigned int lo; __u32 prog; };

/* One stage: its code and the program id the kernel must then report on lo, or -errno. */
static int admission_stage(struct admission *a, const char *line, __u32 *expect) {
    unsigned int id = 0, ifx = 0;
    int rc = 0;
    *expect = 0;
    if (sscanf(line, "ADMIT_STAGE:ATTACHED:%u:%u", &id, &ifx) == 2 && id && ifx == a->lo) {
        rc = check_child_caps(a->child, a->caps);
        *expect = a->prog = id;
        return rc ? rc : 'A';
    }
    if (!strcmp(line, "ADMIT_STAGE:FOREIGN\n") || !strcmp(line, "ADMIT_STAGE:SESSION_CLEARED\n")) {
        *expect = a->prog;
        rc = session_witness(a->prog, line[12]);
        return rc ? rc : line[12];
    }
    if (!strcmp(line, "ADMIT_STAGE:DETACH_OOB\n")) {
        printf("GUEST: oob_detached=%d\n", detach_oob(a->lo));
        return 'O';
    }
    return strcmp(line, "ADMIT_STAGE:DETACHED\n") ? -EPROTO : 'D';
}

/* Admission mode: every stage in order AFSOAD, each confirmed through the kernel, and the
 * child, run as QUAL_UID with exactly the unit's capabilities, must pass. */
static int process_admission(int from_child, int to_child, struct admission *a) {
    char line[1024], seq[16] = {0};
    int n = 0, pass = 0;
    for (;;) {
        __u32 q = 999, expect = 0;
        int rrc = read_line(from_child, line, sizeof(line));
        if (rrc <= 0) { if (rrc < 0) return rrc; break; }
        printf("GUEST: child %s", line);
        pass |= !strcmp(line, "ADMIT_RESULT:PASS\n");
        if (strncmp(line, "ADMIT_STAGE:", 12)) continue;
        int stage = n + 1 < (int)sizeof(seq) ? admission_stage(a, line, &expect) : -EPROTO;
        if (stage < 0) return stage;
        seq[n++] = (char)stage;
        int rc = bpf_xdp_query_id((int)a->lo, XDP_FLAGS_SKB_MODE, &q);
        printf("GUEST: admission_stage=%c query=%d id=%u expect=%u\n", stage, rc, q, expect);
        if (rc || q != expect) return rc ? rc : -EIO;
        if (write(to_child, "+", 1) != 1) return -EPIPE;
    }
    printf("GUEST: admission_stages=%s child_pass=%d\n", seq, pass);
    return pass && !strcmp(seq, "AFSOAD") ? 0 : -ENODATA;
}

static int wait_child(pid_t child) {
    int status = 0;
    for (int i = 0; i < 100; i++) {
        pid_t done = waitpid(child, &status, WNOHANG);
        if (done == child) {
            int code = WIFEXITED(status) ? WEXITSTATUS(status) : -EINTR;
            printf("GUEST: stoq_exit=%d\n", code);
            return code ? -ECHILD : 0;
        }
        if (done < 0) return -errno;
        usleep(100000);
    }
    kill(child, SIGKILL);
    waitpid(child, &status, 0);
    printf("GUEST: stoq_exit=timeout_killed\n");
    return -ETIMEDOUT;
}

static int run_aya(unsigned int lo_ifindex) {
    struct admission a = { .lo = lo_ifindex };
    FILE *mode = fopen("/admission", "r");
    int present = mode != NULL, admission = present && fscanf(mode, "%llx", &a.caps) == 1;
    if (present) fclose(mode);
    if (present && !admission) return -EINVAL;
    int in[2], out[2];
    if (pipe(in) || pipe(out)) return -errno;
    pid_t child = fork();
    if (child < 0) return -errno;
    if (child == 0) {
        if (dup2(in[0], STDIN_FILENO) < 0 || dup2(out[1], STDOUT_FILENO) < 0) _exit(126);
        close(in[0]); close(in[1]); close(out[0]); close(out[1]);
        if (admission && drop_privileges(a.caps)) _exit(125);
        char *const args[] = {"/stoq_aya_qual", NULL};
        execv(args[0], args);
        _exit(127);
    }
    close(in[0]); close(out[1]);
    a.child = child;
    int rc = admission ? process_admission(out[0], in[1], &a) : process_stages(out[0], in[1], lo_ifindex);
    if (rc) kill(child, SIGKILL);
    close(in[1]); close(out[0]);
    int crc = wait_child(child);
    return rc ? rc : crc;
}

static int run_trial(void) {
    int rc = mount_req("proc", "/proc", "proc", 1);
    if (!rc) rc = mount_req("sysfs", "/sys", "sysfs", 1);
    if (!rc) rc = mount_req("devtmpfs", "/dev", "devtmpfs", 1);
    if (rc) { printf("GUEST: mount_base=%d\n", rc); return rc; }
    rc = mount_req("bpf", "/sys/fs/bpf", "bpf", 0);
    printf("GUEST: mount_bpffs=%d\n", rc);
    if (rc) return rc;
    struct rlimit lim = {RLIM_INFINITY, RLIM_INFINITY};
    if (setrlimit(RLIMIT_MEMLOCK, &lim) != 0) return -errno;
    rc = loopback_up();
    printf("GUEST: loopback_up=%d\n", rc);
    if (rc) return rc;
    unsigned int lo_ifindex = if_nametoindex("lo");
    if (lo_ifindex == 0) return -ENODEV;
    __u32 pre_id = 999;
    rc = bpf_xdp_query_id((int)lo_ifindex, XDP_FLAGS_SKB_MODE, &pre_id);
    printf("GUEST: pre_query=%d pre_id=%u ifindex=%u\n", rc, pre_id, lo_ifindex);
    return (rc || pre_id) ? (rc ? rc : -EEXIST) : run_aya(lo_ifindex);
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("GUEST: aya_qual_start\n");
    int res = run_trial();
    printf("GUEST: result=%s code=%d\n", res ? "FAIL" : "PASS", res);
    sync();
    reboot(RB_POWER_OFF);
    return 1;
}
