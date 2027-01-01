// Isolated guest-only diagnostic for the tracked HyperMesh XDP C program.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <bpf/bpf.h>
#include <bpf/libbpf.h>
#include <errno.h>
#include <linux/if_link.h>
#include <linux/if_xdp.h>
#include <net/if.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#include "hm_binding.h"

#define ITEM(name, ok, fmt, ...) do { int ok_ = (ok); failures += !ok_; \
    printf("GUEST: item=%s pass=%d " fmt "\n", name, ok_, __VA_ARGS__); } while (0)
#define D(i) (c1[i] - c0[i])
#define MX 2147483647
#define MN (-MX - 1)
static int tx, bind_fd, boot_fd, stats_fd, pos_fd, policy_fd, failures;
static int route_fd, xstats_fd, xsk_fd, filter_fd;
static const unsigned char SID_A[32] = {0xA1}, SID_B[32] = {0xB2}, COMMIT[32] = {0xC3};
static const unsigned char DSTOPTS[8] = { 0, 0, 1, 4 }; /* destination-options header, PadN only */
static const unsigned char MATRIX[16] = { 0x48, 0x4D, 3, 13, 0, 0, 0x80, 0x3F }; /* MATRIX header at x = 1.0f */
static const struct in6_addr V4_LOOPBACK = { .s6_addr = { [10] = 0xFF, [11] = 0xFF, [12] = 127, [15] = 1 } };

/* {x_re, x_im, x_sigma, y_re, y_im, equilibrium}, generated from the authorities, not hm_binding.h:
 * cbvs_is_inverse_complement(cbvs_bind(x), cbvs_bind(y)) (cumulos src/core/binding.c sha256 6728310b)
 * AND x_sigma == libqpe_lane_sigma(x_im) (qpe lib/build/libqpe.so sha256 c679e737); the generator
 * also asserted libqpe_lane_fold == cbvs e wherever the fold is not its sentinel (a component == MN,
 * where overflow-free cbvs decides). The last 12 are the int32/zero/sigma-0 boundaries. */
struct vec { int xre, xim, xsig, yre, yim, ok; };
static const struct vec VECS[] = {
    {3,4,1,3,-4,1}, {4,3,1,3,-4,1}, {-3,4,1,3,-4,1}, {0,5,1,3,-4,1}, {3,-4,-1,3,-4,0}, {3,5,1,3,-4,0},
    {5,0,0,3,-4,0}, {5,0,1,3,-4,0}, {5,0,0,5,0,1}, {-5,0,0,5,0,1}, {0,0,0,0,0,1}, {0,0,0,0,1,0},
    {1,-7,-1,7,1,1}, {5,5,1,1,-7,1}, {65536,1,1,0,-1,0}, {1,1,1,1,-1,1}, {2,-1,-1,1,2,1}, {2,1,1,2,1,0},
    {6,8,1,3,-4,0}, {3,4,2,3,-4,0}, {3,4,-128,3,-4,0}, {3,4,-1,3,-4,0}, {0,-5,-1,4,3,1},
    {46341,46340,1,46340,-46341,1}, {46341,46340,1,46341,-46341,0},
    {MX,MX,1,MX,-MX,1}, {MN,5,1,MN,-5,1}, {MN,5,1,MN,-7,0}, {MN,MN,-1,MN,MX,0}, {MN,0,0,MN,0,1},
    {MN,0,0,0,MN,0}, {0,MN,-1,0,MX,0}, {0,MN,-1,MN,0,0}, {MX,0,0,-MX,0,1}, {0,0,1,0,0,0},
    {MN,MN,-1,MN,MN,0}, {-MX,MX,1,MX,-MX,1}};
#define NVEC ((int)(sizeof(VECS) / sizeof(*VECS)))

/* y(A,1) = (3,-4), y(A,2) = (6,-8); budget -1 leaves the bootstrap budget as is (unset until BOOTSTRAP).
 * (4,3) collides with, not conjugates, (3,4). DROPS: magnitude, sign, stale epoch, no claim; a control. */
enum { REFERENCE, BOUNDARY, COLLISION, DROPS, BOOTSTRAP, SESSION, DIRECTION, LOOKUP, FORWARD, DISPATCH, EXPIRED, ITEMS };
static const char *const NAMES[ITEMS] = { "reference_vectors", "arithmetic_boundaries", "equilibrium_collision",
    "unauthorized_drops", "bounded_bootstrap", "session_separation", "direction_separation", "failed_lookup",
    "bootstrap_no_forward", "bootstrap_no_dispatch", "expired_binding" };
static int bad[ITEMS], rows[ITEMS], delivered[ITEMS];
struct pkt { int item; const unsigned char *sid; int dir, re, im, sig, ep, budget, delivered, ctr; };
#define A1(re, im, sig, ep) SID_A, 1, re, im, sig, ep
#define NO_CLAIM NULL, 0, 0, 0, 0, 0
enum { EQ = HM_CTR_EQUILIBRIUM, ADMIT = HM_CTR_BOOTSTRAP_ADMIT, DEV = HM_CTR_DEVIATION, DENY = HM_CTR_BOOTSTRAP_DENY };
static const struct pkt PKTS[] = {
    {COLLISION, A1(4, 3, 1, 42), -1, 1, EQ}, {DROPS, A1(3, 5, 1, 42), -1, 0, DEV}, {DROPS, A1(3, -4, -1, 42), -1, 0, DEV},
    {DROPS, A1(3, 4, 1, 43), -1, 0, HM_CTR_CONTEXT}, {DROPS, NO_CLAIM, -1, 0, DENY}, {DROPS, A1(3, 4, 1, 42), -1, 1, EQ},
    {BOOTSTRAP, NO_CLAIM, 3, 1, ADMIT}, {BOOTSTRAP, NO_CLAIM, -1, 1, ADMIT}, {BOOTSTRAP, NO_CLAIM, -1, 1, ADMIT},
    {BOOTSTRAP, NO_CLAIM, -1, 0, DENY}, {LOOKUP, SID_B, 1, 3, 4, 1, 42, 1, 0, HM_CTR_CONTEXT},
    {LOOKUP, NO_CLAIM, -1, 1, ADMIT}, {LOOKUP, SID_B, 1, 3, 4, 1, 42, -1, 0, HM_CTR_CONTEXT},
    {SESSION, A1(3, 4, 1, 42), 0, 1, EQ}, {SESSION, SID_B, 1, 3, 4, 1, 42, -1, 0, HM_CTR_CONTEXT},
    {DIRECTION, SID_A, 2, 3, 4, 1, 42, -1, 0, DEV}, {DIRECTION, SID_A, 2, 6, 8, 1, 42, -1, 1, EQ},
    {DIRECTION, A1(6, 8, 1, 42), -1, 0, DEV}};

static int loopback_up(void) {
    struct ifreq iface = {0};
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd < 0) return -errno;
    strcpy(iface.ifr_name, "lo");
    int rc = ioctl(fd, SIOCGIFFLAGS, &iface);
    if (!rc) { iface.ifr_flags |= IFF_UP; rc = ioctl(fd, SIOCSIFFLAGS, &iface); }
    if (!rc) { iface.ifr_mtu = 1280; rc = ioctl(fd, SIOCSIFMTU, &iface); } /* IPv6 minimum: UDP fragments */
    int result = rc ? -errno : 0;
    close(fd);
    return result;
}

/* AF_XDP copy-mode socket on lo queue 0 with no fill buffers: a packet redirected to it counts in rx_dropped. */
static int xsk_open(void) {
    static unsigned char umem[4 * 4096] __attribute__((aligned(4096)));
    struct xdp_umem_reg reg = { .addr = (__u64)(unsigned long)umem, .len = sizeof(umem), .chunk_size = 4096 };
    struct sockaddr_xdp at = { .sxdp_family = AF_XDP, .sxdp_ifindex = if_nametoindex("lo"), .sxdp_flags = XDP_COPY };
    int n = 64, fd = socket(AF_XDP, SOCK_RAW, 0);
    return fd < 0 || setsockopt(fd, SOL_XDP, XDP_UMEM_REG, &reg, sizeof(reg)) || setsockopt(fd, SOL_XDP, XDP_RX_RING, &n, 4) ||
           setsockopt(fd, SOL_XDP, XDP_UMEM_FILL_RING, &n, 4) || setsockopt(fd, SOL_XDP, XDP_UMEM_COMPLETION_RING, &n, 4) ||
           bind(fd, (struct sockaddr *)&at, sizeof(at)) ? (n = -errno, close(fd), n) : fd;
}

static int receiver(const struct in6_addr *ip, unsigned short port) {
    struct timeval wait = { .tv_usec = 200000 };
    int fd = socket(AF_INET6, SOCK_DGRAM, 0);
    if (fd < 0) return -errno;
    struct sockaddr_in6 addr = { .sin6_family = AF_INET6, .sin6_port = htons(port) };
    addr.sin6_addr = *ip;
    if (setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &wait, sizeof(wait)) ||
        bind(fd, (struct sockaddr *)&addr, sizeof(addr))) {
        int error = -errno;
        close(fd);
        return error;
    }
    return fd;
}

/* Real packet over the attached loopback: 1 delivered intact, 0 not, <0 error. */
static int deliver(int rx, const struct in6_addr *ip, unsigned short port, const void *buf, size_t len) {
    struct sockaddr_in6 dst = { .sin6_family = AF_INET6, .sin6_port = htons(port), .sin6_addr = *ip };
    unsigned char got[3072];
    if (sendto(tx, buf, len, 0, (struct sockaddr *)&dst, sizeof(dst)) != (ssize_t)len) return -EIO;
    ssize_t n = recv(rx, got, sizeof(got), 0);
    return n < 0 ? (errno == EAGAIN ? 0 : -errno) : (n == (ssize_t)len && !memcmp(got, buf, len) ? 1 : -EIO);
}

/* HMESH_HDR_BINDING claim; `tag` lands in the ignored reserved byte to make payloads unique. */
static size_t claim(unsigned char *buf, const unsigned char *sid, int dir, int re, int im, int sig, __u64 ep, int tag) {
    struct hm_binding_claim c = { .epoch = htobe64(ep), .re = htonl(re), .im = htonl(im),
                                  .direction = dir, .sigma = sig, .reserved = { tag } };
    memcpy(c.session_id, sid, 32), memcpy(c.commitment, COMMIT, 32);
    memcpy(buf, (unsigned char[4]){ 0x48, 0x4D, HMESH_HDR_BINDING, sizeof(c) }, 4), memcpy(buf + 4, &c, sizeof(c));
    return 4 + sizeof(c);
}

/* Write (put) or read back the userspace expected state y for (sid, dir). */
static int state(int put, const unsigned char *sid, __u32 dir, struct hm_binding_value *v) {
    struct hm_binding_key k = { .direction = dir };
    memcpy(k.session_id, sid, 32), memcpy(k.commitment, COMMIT, 32);
    return put ? bpf_map_update_elem(bind_fd, &k, v, BPF_ANY) : bpf_map_lookup_elem(bind_fd, &k, v);
}

/* Sum each per-CPU gate counter; ~0 marks a failed read. */
enum { RDR = HM_CTR_COUNT, SPENT, NS }; /* then stats_map packets_redirected and hm_bootstrap.spent */
static void snap(__u64 *out) {
    __u64 v[64];
    __u64 x[256]; /* stats_map: struct xdp_stats per CPU */
    int cpus = libbpf_num_possible_cpus();
    for (__u32 i = 0; i < HM_CTR_COUNT; i++) {
        out[i] = cpus < 1 || cpus > 64 || bpf_map_lookup_elem(stats_fd, &i, v) ? ~0ULL : 0;
        for (int c = 0; c < cpus && out[i] != ~0ULL; c++) out[i] += v[c];
    }
    out[RDR] = cpus < 1 || cpus > 64 || bpf_map_lookup_elem(xstats_fd, &(__u32){0}, x) ? ~0ULL : 0;
    for (int c = 0; c < cpus && out[RDR] != ~0ULL; c++) out[RDR] += x[c * 4 + 2]; /* packets_redirected */
    failures += out[RDR] == ~0ULL || bpf_map_lookup_elem(boot_fd, &(__u32){0}, x), out[SPENT] = x[1];
}

/* CLOCK_MONOTONIC, the clock bpf_ktime_get_ns() reads, `ahead` seconds from now; 0 if unreadable. */
static __u64 mono_ns(__u64 ahead) {
    struct timespec t;
    return clock_gettime(CLOCK_MONOTONIC, &t) ? 0 : (t.tv_sec + ahead) * 1000000000ULL + t.tv_nsec;
}

static int count_keys(int fd) {
    unsigned char a[64], b[64];
    int n = 0;
    while (!bpf_map_get_next_key(fd, n ? (n % 2 ? b : a) : NULL, n % 2 ? a : b)) n++;
    return n;
}

/* Raw fragment pair to [::1]:port whose first fragment ends inside its extension-header chain
 * (dest-opts | dest-opts, UDP split across two fragments): 1 delivered, 0 not, <0 send error. */
static int split_chain(int rx, unsigned short port) {
    unsigned char f1[56] = { 0x60, [5] = 16, [6] = 44, [7] = 64, [23] = 1, [39] = 1, [40] = 60, [43] = 1,
                             [47] = port & 0xFF, [48] = 60, [50] = 1, [51] = 4 };
    unsigned char f2[72] = { 0x60, [5] = 32, [6] = 44, [7] = 64, [23] = 1, [39] = 1, [40] = 60, [43] = 8,
                             [47] = port & 0xFF, [48] = 17, [50] = 1, [51] = 4, [56] = 0x30, [57] = 0x39,
                             [58] = port >> 8, [59] = port & 0xFF, [61] = 16, [64] = 's', 'p', 'l', 'i', 't', 'c', 'h', 'n' };
    __u32 sum = 1 + 1 + 16 + IPPROTO_UDP; /* pseudo-header ::1 -> ::1 */
    for (int i = 56; i < 72; i += 2) sum += f2[i] << 8 | f2[i + 1];
    sum = (sum & 0xFFFF) + (sum >> 16), sum = ~(sum + (sum >> 16)) & 0xFFFF, sum = sum ? sum : 0xFFFF;
    f2[62] = sum >> 8, f2[63] = sum & 0xFF;
    struct sockaddr_in6 dst = { .sin6_family = AF_INET6, .sin6_addr = IN6ADDR_LOOPBACK_INIT };
    unsigned char got[128];
    int raw = socket(AF_INET6, SOCK_RAW, IPPROTO_RAW);
    int sent = raw >= 0 && sendto(raw, f1, sizeof(f1), 0, (struct sockaddr *)&dst, sizeof(dst)) == (ssize_t)sizeof(f1)
               && sendto(raw, f2, sizeof(f2), 0, (struct sockaddr *)&dst, sizeof(dst)) == (ssize_t)sizeof(f2);
    close(raw);
    ssize_t n = sent ? recv(rx, got, sizeof(got), 0) : -2;
    return n == 8 && !memcmp(got, f2 + 64, 8) ? 1 : (n == -1 && errno == EAGAIN ? 0 : -EIO);
}

/* One real packet to [::1]:9292: require its delivery outcome and exactly one tick of its counter. */
static void row(int rx, const struct pkt *p, int tag, int shape) { /* 1: dest-opts header, 2: fragmented */
    unsigned char b[3000] = { 0 };
    __u64 c0[NS], c1[NS], moved = 0;
    size_t len = p->sid ? claim(b, p->sid, p->dir, p->re, p->im, p->sig, p->ep, tag)
                        : (size_t)snprintf((char *)b, sizeof(b), "no-claim-%d", tag);
    len = shape == 2 ? sizeof(b) : len;
    if (shape == 3) memcpy(b, MATRIX, 16), b[16] = tag, len = 17; /* 3: claimless MATRIX header, hop count = tag */
    snap(c0);
    int got = setsockopt(tx, IPPROTO_IPV6, IPV6_DSTOPTS, DSTOPTS, shape == 1 ? 8 : 0) ? -errno
              : deliver(rx, &in6addr_loopback, 9292, b, len);
    snap(c1);
    for (int c = 0; c < HM_CTR_COUNT; c++) moved += D(c);
    int good = got == p->delivered && D(p->ctr) == 1 && moved == 1 && D(SPENT) == (p->ctr == ADMIT) &&
               D(RDR) == (p->ctr == EQ && !p->delivered); /* equilibrium is undelivered only when redirected */
    printf("GUEST: packet item=%s row=%d delivered=%d expect_counter=%d moved=%llu redirected=%llu spent=%llu ok=%d\n",
           NAMES[p->item], tag, got, p->ctr, moved, D(RDR), D(SPENT), good);
    bad[p->item] += !good, rows[p->item]++, delivered[p->item] += got == 1;
}

static void packet_items(int rx, int rx9293, int rx4) {
    struct hm_binding_value y[2] = { { .epoch = 42, .re = 3, .im = -4 }, { .epoch = 42, .re = 6, .im = -8 } }, after[2];
    y[0].deadline = y[1].deadline = mono_ns(3600); /* every binding written here authorizes for an hour */
    for (int i = 0; i < NVEC; i++) {
        const struct vec *v = &VECS[i];
        struct pkt p = { i < NVEC - 12 ? REFERENCE : BOUNDARY, A1(v->xre, v->xim, v->xsig, 42), -1, v->ok, v->ok ? EQ : DEV };
        struct hm_binding_value expect = { .epoch = 42, .re = v->yre, .im = v->yim, .deadline = y[0].deadline };
        bad[p.item] += state(1, SID_A, 1, &expect) || hm_equilibrium_mismatch(v->xre, v->xim, v->xsig, v->yre, v->yim) == v->ok;
        row(rx, &p, i, 0);
    }
    int set = state(1, SID_A, 1, &y[0]) || state(1, SID_A, 2, &y[1]) || state(0, SID_A, 1, &y[0]) ||
              state(0, SID_A, 2, &y[1]);
    for (int i = 0; i < (int)(sizeof(PKTS) / sizeof(*PKTS)); i++) {
        struct hm_bootstrap budget = { .budget = PKTS[i].budget };
        __u32 zero = 0;
        if (PKTS[i].budget >= 0) set |= bpf_map_update_elem(boot_fd, &zero, &budget, BPF_ANY);
        row(rx, &PKTS[i], 2 * NVEC + i, 0); /* clear of the tags below */
    }
    struct hm_binding_value expired = { .epoch = 42, .re = 3, .im = -4, .deadline = mono_ns(0) }; /* passed on arrival */
    set |= state(1, SID_A, 1, &expired);
    row(rx, &(struct pkt){ EXPIRED, A1(3, 4, 1, 42), -1, 0, HM_CTR_CONTEXT }, NVEC + 22, 0); /* equilibrium, expired */
    row(rx, &(struct pkt){ EXPIRED, A1(3, 5, 1, 42), -1, 0, DEV }, NVEC + 23, 0); /* deviating, expired */
    set |= state(1, SID_A, 1, &y[0]);
    row(rx, &PKTS[4], NVEC + 16, 1); /* DROPS no claim and claim again with a destination-options */
    row(rx, &PKTS[5], NVEC + 17, 1); /* header, then no claim as 3000 bytes fragmented at MTU 1280 */
    row(rx, &PKTS[4], NVEC + 18, 2);
    __u64 c0[NS], c1[NS];
    snap(c0);
    int split = split_chain(rx, 9292), split9293 = split_chain(rx9293, 9293); /* dropped whatever the port */
    snap(c1);
    printf("GUEST: packet item=unauthorized_drops split_chain_9292=%d split_chain_9293=%d gate_counters_unchanged=%d\n",
           split, split9293, !memcmp(c0, c1, sizeof(c0)));
    bad[DROPS] += split || split9293 || memcmp(c0, c1, sizeof(c0)), rows[DROPS] += 2;
    unsigned char filter[32] = { [15] = 1, [31] = 1 }; /* filter_map (::1, ::1) */
    __u32 zero = 0, route[2] = { 1, 1 }, redirect = 3; /* routing_map: egress lo, active; filter action 3 */
    struct hm_bootstrap one = { .budget = 1 };
    bad[FORWARD] += bpf_map_update_elem(route_fd, MATRIX + 4, route, 0) || bpf_map_update_elem(boot_fd, &zero, &one, 0);
    row(rx, &(struct pkt){ FORWARD, NO_CLAIM, 1, 1, ADMIT }, NVEC + 19, 3);
    int xsk = xsk_open();
    bad[DISPATCH] += xsk < 0 || bpf_map_update_elem(xsk_fd, &zero, &xsk, 0) ||
                     bpf_map_update_elem(filter_fd, filter, &redirect, 0) || bpf_map_update_elem(boot_fd, &zero, &one, 0);
    row(rx, &(struct pkt){ DISPATCH, NO_CLAIM, 1, 1, ADMIT }, NVEC + 20, 0);
    row(rx, &(struct pkt){ DISPATCH, A1(3, 4, 1, 42), -1, 0, EQ }, NVEC + 21, 0); /* control: equilibrium redirects */
    struct xdp_statistics xst = { 0 };
    bad[DISPATCH] += getsockopt(xsk, SOL_XDP, XDP_STATISTICS, &xst, &(socklen_t){ sizeof(xst) }) || xst.rx_dropped != 1;
    bad[DISPATCH] += !!bpf_map_delete_elem(xsk_fd, &zero), bad[DISPATCH] += !!bpf_map_delete_elem(filter_fd, filter) + !!close(xsk);
    printf("GUEST: packet item=bootstrap_no_dispatch xsk=%d xsk_rx_dropped=%llu\n", xsk, xst.rx_dropped);
    int same = !set && !state(0, SID_A, 1, &after[0]) && !state(0, SID_A, 2, &after[1]) &&
               !memcmp(y, after, sizeof(y)) && count_keys(bind_fd) == 2;
    int pos = count_keys(pos_fd), policy = count_keys(policy_fd);
    for (int i = 0; i < ITEMS; i++)
        ITEM(NAMES[i], !bad[i] && same && !pos && !policy, "rows=%d delivered=%d failed=%d binding_unchanged=%d "
             "pos_header_entries=%d policy_entries=%d", rows[i], delivered[i], bad[i], same, pos, policy);
    unsigned char b[3000] = { 0 };
    size_t len = claim(b, SID_A, 1, 3, 5, 1, 42, 0); /* a claim the gate would drop on 9292 */
    snap(c0);
    int p9293 = deliver(rx9293, &in6addr_loopback, 9293, b, len), v4 = deliver(rx4, &V4_LOOPBACK, 9292, b, len);
    int opt = !setsockopt(tx, IPPROTO_IPV6, IPV6_DSTOPTS, DSTOPTS, 8) && deliver(rx9293, &in6addr_loopback, 9293, b, len) == 1;
    int frag = !setsockopt(tx, IPPROTO_IPV6, IPV6_DSTOPTS, NULL, 0) && deliver(rx9293, &in6addr_loopback, 9293, b, 3000) == 1;
    snap(c1);
    ITEM("control_traffic", p9293 == 1 && v4 == 1 && opt && frag && !memcmp(c0, c1, sizeof(c0)), "ipv6_udp9293=%d "
         "ipv4_udp9292=%d dstopts_9293=%d fragmented_9293=%d gate_counters_unchanged=%d", p9293, v4, opt, frag,
         !memcmp(c0, c1, sizeof(c0)));
}

static int detach_checked(int ifindex) {
    __u32 after = 999;
    int detach = bpf_xdp_detach(ifindex, XDP_FLAGS_SKB_MODE, NULL);
    int query = bpf_xdp_query_id(ifindex, XDP_FLAGS_SKB_MODE, &after);
    printf("GUEST: detach=%d post_query=%d post_id=%u\n", detach, query, after);
    ITEM("detach", !detach && !query && !after, "post_id=%u", after);
    return detach ? detach : (query ? query : (after ? -EIO : 0));
}

static int run_trial(void) {
    struct bpf_object *obj = NULL;
    struct bpf_program *prog;
    struct bpf_prog_info info = {0};
    struct rlimit limit = {RLIM_INFINITY, RLIM_INFINITY};
    __u32 len = sizeof(info), attached_id = 0;
    int ifindex, result, attached = 0;
    mount("proc", "/proc", "proc", 0, NULL);
    mount("sysfs", "/sys", "sysfs", 0, NULL);
    result = loopback_up();
    printf("GUEST: loopback_up=%d\n", result);
    if (result) return result;
    ifindex = if_nametoindex("lo");
    setrlimit(RLIMIT_MEMLOCK, &limit);
    obj = bpf_object__open_file("/hypermesh_xdp.o", NULL);
    result = libbpf_get_error(obj);
    if (result) { obj = NULL; goto cleanup; }
    result = bpf_object__load(obj);
    printf("GUEST: kernel_load=%d\n", result);
    if (result) goto cleanup;
    prog = bpf_object__find_program_by_name(obj, "hypermesh_xdp_filter");
#define MAP_FD(name) bpf_map__fd(bpf_object__find_map_by_name(obj, name))
    bind_fd = MAP_FD(HM_MAP_BINDING), boot_fd = MAP_FD(HM_MAP_BOOTSTRAP), stats_fd = MAP_FD(HM_MAP_STATS);
    pos_fd = MAP_FD("pos_header_map"), policy_fd = MAP_FD("policy_map");
    route_fd = MAP_FD("routing_map"), xstats_fd = MAP_FD("stats_map"), xsk_fd = MAP_FD("xsk_map"), filter_fd = MAP_FD("filter_map");
    if (!prog || (bind_fd | boot_fd | stats_fd | pos_fd | policy_fd) < 0) { result = -ENOENT; goto cleanup; }
    result = bpf_obj_get_info_by_fd(bpf_program__fd(prog), &info, &len);
    if (result) goto cleanup;
    printf("GUEST: program_id=%u type=%u abi=%d\n", info.id, info.type, HM_BINDING_ABI_VERSION);
    result = bpf_xdp_attach(ifindex, bpf_program__fd(prog),
                            XDP_FLAGS_SKB_MODE | XDP_FLAGS_UPDATE_IF_NOEXIST, NULL);
    printf("GUEST: attach=%d\n", result);
    if (result) goto cleanup;
    attached = 1;
    result = bpf_xdp_query_id(ifindex, XDP_FLAGS_SKB_MODE, &attached_id);
    printf("GUEST: attached_query=%d attached_id=%u\n", result, attached_id);
    ITEM("kernel_load", !result && attached_id == info.id, "program_id=%u attached_id=%u", info.id, attached_id);
    int rx = receiver(&in6addr_loopback, 9292), rx9293 = receiver(&in6addr_loopback, 9293);
    int rx4 = receiver(&V4_LOOPBACK, 9292);
    tx = socket(AF_INET6, SOCK_DGRAM, 0);
    result = rx < 0 ? rx : rx9293 < 0 ? rx9293 : rx4 < 0 ? rx4 : tx < 0 ? -EBADF : 0;
    if (!result) {
        packet_items(rx, rx9293, rx4);
        result = failures ? -EPROTO : 0;
    }
    close(rx); close(rx9293); close(rx4); close(tx);
cleanup:
    if (attached) { int det = detach_checked(ifindex); if (!result) result = det; }
    else printf("GUEST: detach=skipped_not_attached\n");
    bpf_object__close(obj);
    return result;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("GUEST: trial_start\n");
    int result = run_trial();
    printf("GUEST: result=%s code=%d\n", result ? "FAIL" : "PASS", result);
    sync();
    reboot(RB_POWER_OFF);
    return 1;
}
