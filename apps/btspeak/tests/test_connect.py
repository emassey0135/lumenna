"""Finding the store: the app has to land on the same directory `lum` does."""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from core import profile_directory  # noqa: E402


class FindingTheProfile(unittest.TestCase):
    def directory(self, **environment):
        with mock.patch.dict(os.environ, environment, clear=False):
            for key in ("LUMENNA_PROFILE", "XDG_DATA_HOME"):
                if key not in environment:
                    os.environ.pop(key, None)
            return profile_directory()

    def test_an_explicit_profile_wins(self):
        self.assertEqual(
            self.directory(LUMENNA_PROFILE="/srv/tasks", XDG_DATA_HOME="/data"),
            Path("/srv/tasks"),
        )

    def test_xdg_data_home_is_honoured_as_lum_honours_it(self):
        self.assertEqual(self.directory(XDG_DATA_HOME="/data"), Path("/data/lumenna"))

    def test_without_it_the_store_is_under_local_share(self):
        self.assertEqual(self.directory(), Path.home() / ".local" / "share" / "lumenna")

    def test_a_relative_xdg_data_home_is_ignored_as_the_specification_says(self):
        self.assertEqual(
            self.directory(XDG_DATA_HOME="relative/path"),
            Path.home() / ".local" / "share" / "lumenna",
        )


class Leaving(unittest.TestCase):
    #: An app still held as Python ends, as a menu's closures hold it.
    LEFT_OPEN = """
import sys
sys.path[:0] = sys.argv[1:3]
import btspeak_stub
btspeak_stub.install()
import core
from session import Session
session = Session(core.Core())
session.ready()
session.itself = session
"""

    def test_python_ends_cleanly_with_an_app_still_open(self):
        here = Path(__file__).resolve().parent
        # Several times: the app's thread and Python's end race.
        for _ in range(10):
            with tempfile.TemporaryDirectory() as profile:
                environment = {**os.environ, "LUMENNA_PROFILE": profile, "XDG_CONFIG_HOME": f"{profile}/config",
                               "LUMENNA_BACKUP_DIR": f"{profile}/backups"}
                ended = subprocess.run([sys.executable, "-c", self.LEFT_OPEN, str(here.parent), str(here)],
                                       env=environment, capture_output=True, text=True, timeout=60)
            self.assertEqual((ended.returncode, ended.stderr), (0, ""))


if __name__ == "__main__":
    unittest.main()

