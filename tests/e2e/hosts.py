# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Where a node of the gate runs: here, or on a machine reached over SSH. Scenarios do not see which."""
import pathlib
import shlex
import shutil
import signal
import subprocess
import time


class Here:
    """This machine; run.sh puts it in a network namespace of its own."""

    def __init__(self, programs, work):
        self.programs, self.work = pathlib.Path(programs), pathlib.Path(work)

    def path(self, name):
        return self.work / name

    def run(self, argv, env, timeout):
        return subprocess.run(argv, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout)

    def popen(self, argv, env, log):
        return subprocess.Popen(argv, env=env, stdin=subprocess.DEVNULL, stdout=open(log, "ab"), stderr=subprocess.STDOUT)

    def move(self, old, new):
        shutil.move(old, new)

    def socket(self, path):
        return path

    def close(self):
        pass


class Over:
    """A machine reached with `ssh <target>`. Its folder <remote> is emptied first and used for everything.
    <enter> is a command there that runs the nodes' programs, in a network namespace for example."""

    def __init__(self, target, programs, remote, local, options=(), enter=""):
        self.local, self.target, self.enter = pathlib.Path(local), target, enter
        self.local.mkdir(parents=True, exist_ok=True)
        self.ssh = ["ssh", *options, "-o", "BatchMode=yes", "-o", f"ControlPath={self.local}/%C", "-o", "ControlMaster=auto",
                    "-o", "ControlPersist=120", "-o", "ServerAliveInterval=15", target]
        self.work, self.programs, self.forwards, self.count = remote, FarPath(remote, "bin", host=self), [], 0
        if not remote.rstrip("/").endswith("/hypermesh-gate"):
            raise SystemExit("the remote folder is emptied, so its name must be hypermesh-gate")
        self.sh(f"rm -rf {shlex.quote(remote)} && mkdir -p {shlex.quote(remote)}/bin")
        for program in ("hypermesh", "gateway"):
            with open(pathlib.Path(programs) / program, "rb") as source:
                self.sh(f"cat > {remote}/bin/{program} && chmod +x {remote}/bin/{program}", stdin=source)

    def sh(self, script, check=True, **how):
        return subprocess.run([*self.ssh, script], capture_output=True, check=check, **({"input": b""} if not how else how))

    def path(self, name):
        return FarPath(self.work, name, host=self)

    @staticmethod
    def line(argv, env):
        return shlex.join(["env", "-i", *(f"{k}={v}" for k, v in env.items()), *map(str, argv)])

    def run(self, argv, env, timeout):
        return subprocess.run([*self.ssh, f"{self.enter} {self.line(argv, env)}"], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout)

    def popen(self, argv, env, log):
        self.count += 1
        return FarProcess(self, f"{self.work}/{self.count}.pid", self.line(argv, env), log)

    def move(self, old, new):
        self.sh(shlex.join(["mv", str(old), str(new)]))

    def socket(self, path):
        """A socket here that leads to the one there."""
        near = self.local / f"{path.parent.name}.sock"
        self.forwards.append(subprocess.Popen([*self.ssh[:-1], "-o", "ControlPath=none", "-o", "StreamLocalBindUnlink=yes", "-N",
                                               "-L", f"{near}:{path}", self.target], stdin=subprocess.DEVNULL))
        end = time.time() + 10
        while not near.exists() and time.time() < end:
            time.sleep(0.05)
        return near

    def close(self):
        for forward in self.forwards:
            forward.terminate()
            forward.wait()
        self.forwards = []
        self.sh(f"cd {self.work} && find . -mindepth 1 -maxdepth 1 ! -name bin -exec rm -rf {{}} +")


class FarPath(pathlib.PurePosixPath):
    """The few things scenarios do with files, done over there."""

    def __init__(self, *parts, host):
        super().__init__(*parts)
        self.host = host

    def with_segments(self, *parts):
        return FarPath(*parts, host=self.host)

    def _do(self, *argv, check=True, **how):
        return self.host.sh(shlex.join(argv), check=check, **how)

    def mkdir(self, parents=False, exist_ok=False):
        self._do("mkdir", *(["-p"] if parents or exist_ok else []), str(self))

    def write_bytes(self, data):
        self.host.sh(f"cat > {shlex.quote(str(self))}", input=data)

    def write_text(self, text):
        self.write_bytes(text.encode())

    def read_bytes(self):
        return self._do("cat", str(self)).stdout

    def read_text(self, errors="strict"):
        return self.read_bytes().decode(errors=errors)

    def exists(self):
        return self._do("test", "-e", str(self), check=False).returncode == 0

    def rglob(self, name):
        found = self._do("find", str(self), "-name", name).stdout.decode().splitlines()
        return [self.with_segments(path) for path in found]


class FarProcess:
    """A program over there; what it prints ends up in a log here."""

    def __init__(self, host, pidfile, line, log):
        self.host, self.pidfile = host, pidfile
        script = f"rm -f {pidfile}; (echo $BASHPID > {pidfile}; exec {line})"
        self.near = subprocess.Popen([*host.ssh, f"{host.enter} bash -c {shlex.quote(script)}"], stdin=subprocess.DEVNULL,
                                     stdout=open(log, "ab"), stderr=subprocess.STDOUT)
        self.poll, self.wait = self.near.poll, self.near.wait

    def send_signal(self, number):
        self.host.sh(f"kill -{int(number)} $(cat {self.pidfile})", check=False)

    def terminate(self):
        self.send_signal(signal.SIGTERM)

    def kill(self):
        self.send_signal(signal.SIGKILL)
