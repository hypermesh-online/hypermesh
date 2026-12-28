/* Copyright 2026 Hypermesh Foundation. All rights reserved.
 * Licensed under the Business Source License 1.1. */
/* First program of a gate VM (vms.py): modules, then a root made of the host's read-only /usr and
 * the read-only folder /seed, everything else in memory; then /seed/guest.sh. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

static void must(int failed, const char *what) {
    if (failed) { perror(what); sync(); reboot(RB_POWER_OFF); }
}

int main(void) {
    const char *dirs[] = {"usr", "seed", "etc", "run", "tmp", "root", "var", "data", "proc", "sys", "dev"};
    char name[64], path[80];
    mkdir("/dev", 0755);
    mount("devtmpfs", "/dev", "devtmpfs", 0, "");
    int console = open("/dev/console", O_RDWR);
    for (int fd = 0; fd < 3; fd++) dup2(console, fd);
    FILE *list = fopen("/modules", "r");
    must(!list, "modules");
    while (fscanf(list, "%63s", name) == 1) {
        int fd = open(name, O_RDONLY);
        must(fd < 0 || syscall(SYS_finit_module, fd, "", 0), name);
        close(fd);
    }
    mkdir("/new", 0755);
    must(mount("tmpfs", "/new", "tmpfs", 0, "mode=755"), "root");
    for (unsigned i = 0; i < sizeof dirs / sizeof *dirs; i++) {
        snprintf(path, sizeof path, "/new/%s", dirs[i]);
        mkdir(path, 0755);
    }
    const char *how = "trans=virtio,version=9p2000.L,cache=loose,msize=512000,access=any";
    must(mount("usr", "/new/usr", "9p", MS_RDONLY, how), "usr");
    must(mount("seed", "/new/seed", "9p", MS_RDONLY, how), "seed");
    must(symlink("usr/bin", "/new/bin") || symlink("usr/bin", "/new/sbin") ||
         symlink("usr/lib", "/new/lib") || symlink("usr/lib", "/new/lib64"), "links");
    must(mount("proc", "/new/proc", "proc", 0, "") || mount("sysfs", "/new/sys", "sysfs", 0, "") ||
         mount("devtmpfs", "/new/dev", "devtmpfs", 0, ""), "proc, sys, dev");
    must(chroot("/new") || chdir("/"), "chroot");
    setenv("PATH", "/usr/bin", 1);
    execl("/usr/bin/bash", "bash", "/seed/guest.sh", (char *)NULL);
    must(1, "guest.sh");
}
