import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

DRIVER = Path(__file__).with_name("driver.py").read_text()


class DebuggerTest(unittest.TestCase):
    def setUp(self):
        project = tempfile.TemporaryDirectory()
        self.addCleanup(project.cleanup)
        self.root = Path(project.name).resolve()
        self.main = self.root / "main.py"

    def debug(self, source, *commands):
        self.main.write_text(source)
        process = subprocess.run(
            [sys.executable, "-u", "-c", DRIVER, str(self.main)],
            cwd=self.root, timeout=5, capture_output=True, text=True,
            input="".join(json.dumps(command) + "\n" for command in commands),
        )
        self.assertEqual(process.returncode, 0, process.stderr)
        return [json.loads(line) for line in process.stdout.splitlines()], process.stderr

    def test_return_to_caller_skipped_by_continue(self):
        helper = self.root / "helper.py"
        helper.write_text("def add(x):\n    return x + 1\n")
        frames, log = self.debug(
            "from helper import add\ndef outer():\n    y = add(10)\n    return y\nprint(outer())\n",
            ("continue", [[str(helper), 2]]), ("out", []), ("continue", []),
        )
        self.assertEqual([f["function"] for f in frames], ["<module>", "add", "outer"])
        self.assertIn("y : int = 11", frames[-1]["variables"])
        self.assertEqual(log, "11\n")

    def test_real_main_module_and_private_stdin(self):
        _, log = self.debug(
            "import __main__, sys\nassert globals() is vars(__main__)\n"
            "assert sys.argv == [__file__]\nprint(repr(sys.stdin.read()))\n",
            ("over", []), ("over", []), ("over", []), ("continue", []),
        )
        self.assertEqual(log, "''\n")
