// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

/* Conjugate-binding gate ABI and its one exact equilibrium test, shared by hypermesh_xdp.c
 * (clang -target bpf) and host C (gcc). Claim x matches state y iff e(x) == e(y) and sigma(x) +
 * sigma(y) == 0, e = re^2 + im^2, sigma = sign(im): cbvs_is_inverse_complement(cbvs_bind(x),
 * cbvs_bind(y)), libqpe_lane_fold, libqpe_lane_sigma. Values share e: validation, not authentication. */
#ifndef HM_BINDING_H
#define HM_BINDING_H
#include <linux/bpf.h>
#include <linux/types.h>

#define HM_BINDING_ABI_VERSION 2
#define HMESH_HDR_BINDING 0x05 /* hmesh_header.type, first extension after UDP */
#define HM_MAP_BINDING   "hm_binding_map" /* HASH[4096] key/value below, RDONLY_PROG */
#define HM_MAP_BOOTSTRAP "hm_bootstrap"   /* ARRAY[1] of struct hm_bootstrap */
#define HM_MAP_STATS     "hm_gate_stats"  /* PERCPU_ARRAY[HM_CTR_COUNT] of __u64 */

/* hm_gate_stats indices; every gated packet increments exactly one. */
#define HM_CTR_EQUILIBRIUM     0 /* pass */
#define HM_CTR_BOOTSTRAP_ADMIT 1 /* pass to the local stack only, one budget unit spent */
#define HM_CTR_DEVIATION       2 /* drop: e(x) != e(y), deviation != 0, or bad sigma, expired or not */
#define HM_CTR_CONTEXT         3 /* drop: no binding for the claimed context, epoch differs, or deadline
                                  * passed on a claim otherwise in equilibrium */
#define HM_CTR_BOOTSTRAP_DENY  4 /* drop: no claim, budget 0 or spent */
#define HM_CTR_MALFORMED       5 /* drop: claim length or direction invalid */
#define HM_CTR_COUNT           6
/* Wire claim, hmesh_header.length 88, network byte order. re/im span int32,
 * so each square is <= 2^62 and e <= 2^63: exact in u64, no domain gap. */
struct hm_binding_claim {
    __u8   session_id[32];  /* Step 02 session_id */
    __u8   commitment[32];  /* Step 02 bilateral_commitment() */
    __be64 epoch;
    __be32 re, im;
    __u8   direction;       /* Direction::code(): 1 or 2 */
    __s8   sigma;           /* claimed sign(im); anything else mismatches */
    __u8   reserved[6];     /* ignored */
};
/* hm_binding_map entry, host byte order, written only by userspace. */
struct hm_binding_key {
    __u8  session_id[32];
    __u8  commitment[32];
    __u32 direction;        /* Direction::code() */
    __u32 reserved;         /* zero, else the entry is unreachable */
};
struct hm_binding_value {
    __u64 epoch;
    __s32 re, im;           /* expected state y */
    __u64 deadline;         /* CLOCK_MONOTONIC ns (bpf_ktime_get_ns); authorizes only while now < deadline */
};
struct hm_bootstrap {       /* hm_bootstrap[0]; userspace sets budget, zeroes spent */
    __u64 budget;           /* 0 = deny */
    __u64 spent;            /* kernel: atomic add per admission attempt */
};

#define HM_OFF(t, f) __builtin_offsetof(struct t, f)
_Static_assert(sizeof(struct hm_binding_claim) == 88 && HM_OFF(hm_binding_claim, epoch) == 64 &&
               HM_OFF(hm_binding_claim, re) == 72 && HM_OFF(hm_binding_claim, im) == 76 &&
               HM_OFF(hm_binding_claim, direction) == 80 && HM_OFF(hm_binding_claim, sigma) == 81 &&
               sizeof(struct hm_binding_key) == 72 && HM_OFF(hm_binding_key, commitment) == 32 &&
               HM_OFF(hm_binding_key, direction) == 64 && sizeof(struct hm_binding_value) == 24 &&
               HM_OFF(hm_binding_value, re) == 8 && HM_OFF(hm_binding_value, im) == 12 &&
               HM_OFF(hm_binding_value, deadline) == 16 &&
               sizeof(struct hm_bootstrap) == 16 && HM_OFF(hm_bootstrap, spent) == 8, "frozen ABI v2");

#define HM_INLINE static inline __attribute__((always_inline))
HM_INLINE __s32 hm_sigma(__s32 im) { return (im > 0) - (im < 0); }
/* |z|^2: each (__s64)v * v <= 2^62 and the u64 sum <= 2^63, so nothing overflows. */
HM_INLINE __u64 hm_fold(__s32 re, __s32 im) { return (__u64)((__s64)re * re) + (__u64)((__s64)im * im); }

/* Nonzero iff claim (x_re, x_im, x_sigma) is not in equilibrium with y. */
HM_INLINE int hm_equilibrium_mismatch(__s32 x_re, __s32 x_im, __s32 x_sigma, __s32 y_re, __s32 y_im)
{
    __s32 deviation = x_sigma + hm_sigma(y_im);
    __u64 e_diff = hm_fold(x_re, x_im) ^ hm_fold(y_re, y_im);
    return (x_sigma != hm_sigma(x_im)) | (e_diff != 0) | (deviation != 0);
}

#ifdef __bpf__ /* BPF_F_RDONLY_PROG: the verifier rejects any program write to expected state. */
struct { __uint(type, BPF_MAP_TYPE_HASH); __uint(max_entries, 4096); __uint(map_flags, BPF_F_RDONLY_PROG);
         __type(key, struct hm_binding_key); __type(value, struct hm_binding_value); } hm_binding_map SEC(".maps");
struct { __uint(type, BPF_MAP_TYPE_ARRAY); __uint(max_entries, 1);
         __type(key, __u32); __type(value, struct hm_bootstrap); } hm_bootstrap SEC(".maps");
struct { __uint(type, BPF_MAP_TYPE_PERCPU_ARRAY); __uint(max_entries, HM_CTR_COUNT);
         __type(key, __u32); __type(value, __u64); } hm_gate_stats SEC(".maps");
#endif
#endif /* HM_BINDING_H */
