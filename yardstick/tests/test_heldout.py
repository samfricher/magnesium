import contextlib
import io
import shutil
import tempfile
import unittest
from pathlib import Path

import check_plan_build
import lock
import planscore
from common import HERE, Fixture, load

DUMMY = HERE / "dummy" / "course"


def count(result, key):
    return next(c for c in result["counts"] if c["key"] == key)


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


class HeldOutFixture(unittest.TestCase):
    def setUp(self):
        self.fixture = Fixture(lock.HELDOUT)
        self.lists = self.fixture.lists()
        self.plan = self.fixture.plans()["reference"]

    def test_the_held_out_course_is_a_different_subject_with_its_own_names(self):
        dummy = Fixture(DUMMY).lists()
        self.assertEqual(self.fixture.name, "heldout-course")
        mine = {e["id"] for e in self.lists["exercises"]["exercises"]}
        theirs = {e["id"] for e in dummy["exercises"]["exercises"]}
        self.assertFalse(mine & theirs)
        titles = {i["title"].lower() for i in self.lists["slide-ideas"]["ideas"]}
        self.assertFalse(titles & {i["title"].lower() for i in dummy["slide-ideas"]["ideas"]})

    def test_every_material_the_lists_point_at_is_in_the_folder(self):
        files = {p.relative_to(self.fixture.folder).as_posix() for p in self.fixture.folder.rglob("*.md")}
        self.assertEqual(len(files), 5)
        view = load(lock.HELDOUT / "plans" / "reference-map.json")
        self.assertTrue({item["file"] for item in view["items"] if item.get("file")} <= files | {"Study/quiz-2/drills.md"})

    def test_the_reference_plan_gives_every_idea_an_outcome_on_its_course_map(self):
        result = planscore.score(self.plan, self.lists, view=check_plan_build.map_beside(self.plan))
        ideas = count(result, "ideas_with_outcome")
        self.assertEqual((ideas["value"], ideas["of"], ideas["asked"], ideas["carried"], ideas["cut"]), (10, 10, 8, 1, 1))
        added = count(result, "added_ideas_with_outcome")
        self.assertEqual((added["value"], added["of"], added["asked"], added["carried"], added["cut"]), (2, 2, 1, 1, 0))

    def test_the_reference_plan_fits_its_hours_opens_each_block_from_the_top_and_keeps_lecture_order(self):
        result = planscore.score(self.plan, self.lists, view=check_plan_build.map_beside(self.plan))
        minutes = count(result, "minutes_within_hours")
        self.assertEqual((minutes["value"], minutes["planned_minutes"], minutes["hours_minutes"], minutes["hours_from"]), (True, 150, 180, "the learner"))
        top = count(result, "blocks_open_from_top")
        self.assertEqual((top["value"], top["of"]), (3, 3))
        order = count(result, "sections_in_lecture_order")
        self.assertEqual((order["value"], order["of"], order["order_seen"]), (3, 3, ["A", "B", "C"]))
        self.assertEqual([unit["block"] for unit in result["units"]], ["1", "2", "3", "4"])
        self.assertEqual(result["tasks"], 8)

    def test_listed_exercises_set_are_printed_as_information_with_no_score_for_the_one_left_out(self):
        result = planscore.score(self.plan, self.lists, view=check_plan_build.map_beside(self.plan))
        used = result["listed_used"]
        self.assertEqual((used["value"], used["of"]), (7, 8))
        self.assertEqual([item["id"] for item in used["items"] if item["carried"]], ["4.7"])
        self.assertNotIn("4.1", [item["id"] for item in used["items"]])
        self.assertIn("information, not a score", used["note"])
        self.assertNotIn("listed_not_set", str(result))

    def test_without_its_course_map_the_same_plan_scores_lower_so_the_map_is_what_is_read(self):
        bare = planscore.score(self.plan, self.lists)
        self.assertEqual((count(bare, "ideas_with_outcome")["value"], count(bare, "added_ideas_with_outcome")["value"]), (4, 1))
        self.assertIsNone(count(bare, "minutes_within_hours")["value"])

    def test_the_scorer_finds_the_map_saved_beside_a_plan_and_none_where_there_is_none(self):
        self.assertEqual(check_plan_build.map_beside(self.plan)["target"], "quiz-2")
        self.assertIsNone(check_plan_build.map_beside(Path(tempfile.mkdtemp()) / "reference"))

    def test_the_readme_says_what_the_folder_may_not_be_used_for_and_how_to_lock_it_again(self):
        words = (lock.HELDOUT / "README.md").read_text(encoding="utf-8")
        self.assertIn("python3 yardstick/lock.py", words)
        self.assertIn("tune", words)


if __name__ == "__main__":
    unittest.main()
