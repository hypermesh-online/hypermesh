// Isolated PID 1 verifier for production Rust Aya XDP qualification inside KVM.
#define _GNU_SOURCE
#include <bpf/libbpf.h>
#include <errno.h>
#include <linux/if_link.h>
#include <linux/types.h>
#include <net/if.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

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
    int in[2], out[2];
    if (pipe(in) || pipe(out)) return -errno;
    pid_t child = fork();
    if (child < 0) return -errno;
    if (child == 0) {
        if (dup2(in[0], STDIN_FILENO) < 0 || dup2(out[1], STDOUT_FILENO) < 0) _exit(126);
        close(in[0]); close(in[1]); close(out[0]); close(out[1]);
        char *const args[] = {"/stoq_aya_qual", NULL};
        execv(args[0], args);
        _exit(127);
    }
    close(in[0]); close(out[1]);
    int rc = process_stages(out[0], in[1], lo_ifindex);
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
