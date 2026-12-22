import contextlib
import io
import shutil
import tempfile
import unittest
from pathlib import Path

import lock
from common import load


class Lock(unittest.TestCase):
    def test_no_held_out_file_has_changed_since_the_lock_was_written(self):
        self.assertEqual(lock.changed(lock.HELDOUT), [],
                         "a held-out file changed. If that was meant, write the lock again: python3 yardstick/lock.py")

    def test_the_lock_names_every_held_out_file_and_only_those(self):
        locked = load(lock.HELDOUT / lock.LOCK)["sha256"]
        on_disk = {p.relative_to(lock.HELDOUT).as_posix() for p in lock.HELDOUT.rglob("*") if p.is_file() and p.name not in lock.LEFT_OUT}
        self.assertEqual(set(locked), on_disk)
        self.assertIn("README.md", locked)
        self.assertIn("plans/reference/plan.md", locked)
        self.assertTrue(all(len(digest) == 64 for digest in locked.values()))

    def test_a_changed_an_added_and_a_removed_file_are_each_named_until_the_lock_is_written_again(self):
        folder = Path(tempfile.mkdtemp()) / "heldout"
        shutil.copytree(lock.HELDOUT, folder)
        self.assertEqual(lock.changed(folder), [])
        plan = folder / "plans" / "reference" / "plan.md"
        plan.write_text(plan.read_text(encoding="utf-8") + "\nOne more line.\n", encoding="utf-8")
        (folder / "lists" / "new.json").write_text("{}\n", encoding="utf-8")
        (folder / "folder" / "Materials" / "Syllabus.md").unlink()
        self.assertEqual(lock.changed(folder), ["folder/Materials/Syllabus.md", "lists/new.json", "plans/reference/plan.md"])
        with contextlib.redirect_stdout(io.StringIO()) as said:
            lock.main([str(folder)])
        self.assertIn("Locked 14 files", said.getvalue())
        self.assertEqual(lock.changed(folder), [])

    def test_line_ends_alone_do_not_count_as_a_change(self):
        folder = Path(tempfile.mkdtemp()) / "heldout"
        shutil.copytree(lock.HELDOUT, folder)
        readme = folder / "README.md"
        readme.write_bytes(readme.read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n"))
        self.assertEqual(lock.changed(folder), [])

    def test_a_folder_with_no_lock_names_every_file(self):
        folder = Path(tempfile.mkdtemp())
        (folder / "a.md").write_text("a\n", encoding="utf-8")
        self.assertEqual(lock.changed(folder), ["a.md"])


if __name__ == "__main__":
    unittest.main()
