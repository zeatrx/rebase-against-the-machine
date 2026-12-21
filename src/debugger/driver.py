"""Line-delimited JSON on private pipes; the program gets normal output and EOF."""
import sys

# Load the debugger's stdlib dependencies before adding the script directory.
if sys.path[0] == "":
    del sys.path[0]

import bdb
import json
import os
import reprlib
import types

commands = os.fdopen(os.dup(0), encoding="utf-8")
events = os.fdopen(os.dup(1), "w", encoding="utf-8")
with open(os.devnull) as empty:
    os.dup2(empty.fileno(), 0)
os.dup2(2, 1)

root = os.getcwd()
preview = reprlib.Repr()
preview.maxstring = preview.maxother = 200
preview.maxlevel = 3


def variables(frame):
    rows = []
    for key, value in list(frame.f_locals.items()):
        if not isinstance(key, str) or key.startswith("__"):
            continue
        if len(rows) == 200:
            rows.append("…")
            break
        try:
            text = preview.repr(value)[:500]
        except Exception:
            text = "<unavailable>"
        rows.append(f"{key} : {type(value).__name__} = {text}")
    return "\n".join(rows).encode("utf-8", "backslashreplace").decode()


class Debugger(bdb.Bdb):
    def stop_here(self, frame):
        # Step through project code, skipping imports, the venv and stdlib.
        if not super().stop_here(frame):
            return False
        path = self.canonic(frame.f_code.co_filename)
        return (path.startswith(os.path.join(root, ""))
                and not path.startswith(os.path.join(root, ".venv", "")))

    def user_line(self, frame):
        event = dict(path=self.canonic(frame.f_code.co_filename),
                     line=frame.f_lineno, function=frame.f_code.co_name,
                     variables=variables(frame))
        print(json.dumps(event), file=events, flush=True)
        request = commands.readline()
        if not request:
            self.set_quit()
            return
        action, points = json.loads(request)
        self.clear_all_breaks()
        for path, line in points:
            error = self.set_break(path, line)
            if error:
                print(error, file=sys.stderr)
        if action == "into":
            self.set_step()
        elif action == "over":
            self.set_next(frame)
        elif action == "out":
            self.set_return(frame)
        elif action == "continue":
            self.set_continue()
        else:
            raise ValueError(f"Unknown debugger command: {action}")

    def user_return(self, frame, value):
        # A caller skipped by Continue may have no trace function. Resume at
        # its next line rather than presenting a second stop on the return.
        caller = frame.f_back
        if caller and caller is not self.botframe:
            caller.f_trace = self.trace_dispatch
            self.set_step()


sys.argv = sys.argv[1:]
script = sys.argv[0]
sys.path.insert(0, os.path.dirname(script))
main = sys.modules["__main__"] = types.ModuleType("__main__")
main.__file__ = script
with open(script, "rb") as source:
    code = compile(source.read(), script, "exec")
Debugger().run(code, main.__dict__)
