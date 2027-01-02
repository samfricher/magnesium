import unittest

import lock


class Lock(unittest.TestCase):
    def test_no_held_out_file_has_changed_since_the_lock_was_written(self):
        self.assertEqual(lock.changed(lock.HELDOUT), [], "a held-out file changed. If that was meant, write the lock again: python3 yardstick/lock.py")
