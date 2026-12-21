"""Local lifecycle guard, run with system python3 -I -S, never in the image."""
import csv
import io
import os
import re
import select
import subprocess
import sys
import tempfile


def supervise(owner, cli, image, *program):
    root = os.getcwd()
    if root == "/" or os.path.commonpath([root, os.path.realpath(program[-1])]) != root:
        sys.exit("Docker requires a project folder and a script inside it.")
    if os.geteuid() == 0:
        sys.exit("Start the workbench as a regular user to run Docker.")
    host = os.environ.get("DOCKER_HOST") or "unix:///var/run/docker.sock"
    if not host.startswith("unix:///") or os.environ.get("DOCKER_CONTEXT") not in (None, "", "default"):
        sys.exit("Docker requires a local Unix socket. Use the default context and a local DOCKER_HOST.")

    # Docker parses --mount as CSV, including commas and quotes in filenames.
    mount = io.StringIO()
    csv.writer(mount).writerow(["type=bind", "src=" + root, "dst=" + root,
                                "readonly", "bind-recursive=disabled"])
    docker = [cli, "--host=" + host]
    create = [
        *docker, "create", "--pull=never", "--rm", "--interactive",
        "--network=none", "--cap-drop=ALL", "--security-opt=no-new-privileges",
        "--no-healthcheck", f"--user={os.geteuid()}:{os.getegid()}",
        "--mount", mount.getvalue().rstrip("\r\n"), "--workdir", root,
        "--entrypoint", "python3", image, "-B", "-u", *program,
    ]
    # Detect either GIO force-exiting the launcher or the IDE closing the pipe.
    pipe = select.poll()
    pipe.register(0, 0)  # POLLHUP only; leave input for the attached client.

    def closed(timeout):
        return pipe.poll(timeout) or os.getppid() != owner

    # Do not inherit Docker contexts, proxy credentials or client configuration.
    with tempfile.TemporaryDirectory() as config:
        env = {"DOCKER_CONFIG": config, "PATH": os.defpath}
        result = subprocess.run(create, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, env=env)
        if result.returncode:
            return result.returncode
        cid = result.stdout.strip()
        if not re.fullmatch(rb"[0-9a-f]{64}", cid):
            sys.exit("Docker did not return a container ID.")
        client = None
        try:
            if closed(0):
                return 1
            client = subprocess.Popen([*docker, "start", "--attach", "--interactive", cid], env=env)
            while client.poll() is None:
                if closed(100):
                    return 1
            return client.returncode
        finally:
            # --rm handles normal exits. Disconnection can leave a running
            # container, so also remove the exact ID even if the CLI died.
            if client and client.poll() is None:
                client.kill()
                client.wait()
            removed = subprocess.run([*docker, "rm", "--force", "--volumes", cid],
                                     capture_output=True, env=env)
            if removed.returncode and b"No such container" not in removed.stderr:
                print("Docker cleanup failed:", removed.stderr.decode(errors="replace"), file=sys.stderr)


# GIO may SIGKILL its direct child at any point. Keep the owner of the ID
# alive independently through both creation and cleanup, including on Stop.
owner = os.getpid()
worker = os.fork()
if worker:
    _, status = os.waitpid(worker, 0)
    sys.exit(os.waitstatus_to_exitcode(status))
try:
    sys.exit(supervise(owner, *sys.argv[1:]))
except FileNotFoundError as error:
    sys.exit(f"Docker CLI not found: {error.filename}")
