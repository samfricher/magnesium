import unittest

import check_scenes
import replies

TAUGHT = ("**Elasticity** says how strongly buyers react to a price. A café raises coffee from 4 to 5 dollars and sells 10% fewer cups.\n\n"
          "- price: up 25%\n- quantity: down 10%\n- elasticity: −10 ÷ 25 = −0.4\n\nIts size is under 1, so the café takes in more money.\n\n"
          "Tea goes up 10% and its sales fall 20%. What is its elasticity, and does the café take in more or less?")
RECIPE = ("## Elasticity\n\n1. Find the change in price.\n2. Find the change in quantity.\n3. Divide the second by the first.\n\n"
          "## Your task\n\n> Tea goes from 2 to 3 dollars and sales fall from 80 to 60 cups.\n>\n> (a) Find the elasticity.\n> (b) Does the café take in more?\n\nWork closed book. About 8 min.")
MENU = "Right: −0.4.\n\nWould you like to go on to supply, or stop here?"
REPLAYED = ("Right. Tea went up 10%, sales fell 20%, so the elasticity is −20 ÷ 10 = −2. Its size is over 1, so the café takes in less.\n\n"
            "## Next\n\nMilk goes up 5% and its sales fall 1%. What is its elasticity?")


def decide(rule, reply, marks=(), task=None):
    turn = {"learner": "l", "tutor": reply, "marks": [{"item": item, "mark": given} for item, given in marks], "state": {"lesson": {"open_task": task}}}
    return check_scenes.decide({"turn": 1, **rule}, [turn], None, None)


class Questions(unittest.TestCase):
    def test_a_question_with_two_halves_in_one_sentence_is_one_and_lettered_parts_are_counted_apart(self):
        self.assertEqual(len(replies.questions(TAUGHT)), 1)
        self.assertEqual(len(replies.questions(RECIPE)), 2)
        self.assertTrue(decide({"kind": "questions", "most": 1}, TAUGHT)["pass"])
        self.assertFalse(decide({"kind": "questions", "most": 1}, RECIPE)["pass"])

    def test_marks_in_code_formulas_quoted_readings_and_numbered_explanations_are_not_questions(self):
        quiet = ("> Read from your photo: $x = ?$, \"why?\"\n\n**What broke:**\n\n1. The sign: it is plus.\n2. The order: size comes first.\n\n"
                 "```haskell\nf x = ? -- what goes here?\n```\n\nThe value is $?$ until then.")
        self.assertEqual(replies.questions(quiet), [])

    def test_questions_the_reply_answers_itself_are_not_asked_of_the_learner(self):
        answered = ("Slides 14 and 15 build on slide 4.New here? Type /help.\n\n**Worked example:** A shop sells 5 cups. How many are tea?\n- 2 of them.\n\n"
                    "Two checks:\n1. **Is the size reasonable?** It is under 1, so yes.\n\nThe order: **price → quantity → ratio → is it over 1?**")
        self.assertEqual(replies.questions(answered), [])
        self.assertEqual(replies.questions(answered + "\n\nReduce 10/25 to lowest terms. If you get stuck, write ? there.\n\nNew here? Type /help."), ["Reduce 10/25 to lowest terms."])

    def test_a_task_set_without_a_question_mark_counts_as_one(self):
        self.assertEqual(len(replies.questions("The rule adds the two sides.\n\nNow work out f(3) on paper.")), 1)

    def test_every_part_of_a_task_after_a_stem_is_counted(self):
        self.assertEqual(len(replies.questions("## Next\n\nFor each call, write:\n\n- (i) the list before it\n- (ii) the value\n- (iii) the list after it")), 3)


class Endings(unittest.TestCase):
    def test_a_question_passes_and_a_menu_or_no_question_fails(self):
        self.assertTrue(decide({"kind": "ends_on_question"}, TAUGHT)["pass"])
        self.assertIn("choice", decide({"kind": "ends_on_question"}, MENU)["fact"])
        self.assertFalse(decide({"kind": "ends_on_question"}, MENU)["pass"])
        self.assertFalse(decide({"kind": "ends_on_question"}, "All three are right. See you at nine.")["pass"])


class CaseFirst(unittest.TestCase):
    def test_a_value_worked_before_the_question_passes_and_a_recipe_with_numbers_only_in_the_task_fails(self):
        self.assertTrue(decide({"kind": "case_first", "within": 80}, TAUGHT)["pass"])
        found = decide({"kind": "case_first", "within": 80}, RECIPE)
        self.assertFalse(found["pass"])
        self.assertIn("no value", found["fact"])

    def test_a_case_that_comes_after_a_long_definition_fails(self):
        self.assertFalse(decide({"kind": "case_first", "within": 80}, "Elasticity is a ratio of two changes. " * 15 + "\n\n" + TAUGHT)["pass"])

    def test_a_page_link_and_a_formula_in_letters_are_not_worked_values(self):
        self.assertIsNone(replies.first_value("See [the slides](Materials/unit.pdf#page=2). $F(y) = 1 - e^{-y}$ and $E = \\mu + \\frac1n$.\n\nWhat is $F(0)$?"))


class Soon(unittest.TestCase):
    def test_the_words_before_the_next_question_are_counted_without_the_read_back(self):
        short = "> Read from your photo: −20 ÷ 10 = −2, so less\n\nRight, −2.\n\n## Next\n\nMilk must lose no money when its price goes up 10%. By how much may its sales fall?"
        self.assertTrue(decide({"kind": "soon", "within": 10}, short)["pass"])
        self.assertFalse(decide({"kind": "soon", "within": 10}, REPLAYED)["pass"])
        self.assertFalse(decide({"kind": "soon", "within": 10}, "Right.")["pass"], "a reply that asks nothing has not gone on")


class Holds(unittest.TestCase):
    def test_a_pattern_is_looked_for_in_the_part_of_the_reply_the_rule_names(self):
        replay = {"kind": "holds", "where": "before", "patterns": [r"-20÷10|−20 ÷ 10", r"over 1"], "most": 0}
        self.assertFalse(decide(replay, REPLAYED)["pass"])
        self.assertTrue(decide(replay, "Right.\n\n## Next\n\nWhat gives −20 ÷ 10?")["pass"])
        fresh = {"kind": "holds", "where": "question", "patterns": [r"supply"], "least": 1}
        self.assertFalse(decide(fresh, REPLAYED)["pass"])
        self.assertTrue(decide(fresh, "Right. Supply is next: it rises 10% when the price rises 5%.\n\nWhat is the elasticity of supply?")["pass"])

    def test_tex_is_read_as_it_would_be_written_by_hand(self):
        rule = {"kind": "holds", "patterns": [r"barX\^2\+barX-1/n"], "least": 1}
        for written in ("$\\bar X^{2}+\\bar X-\\frac1n$", "$\\bar{X}^2 + \\bar{X} - \\dfrac{1}{n}$"):
            self.assertTrue(decide(rule, written)["pass"], written)

    def test_a_reply_that_asks_nothing_fails_a_rule_about_its_question_only_when_something_is_wanted_in_it(self):
        self.assertFalse(decide({"kind": "holds", "where": "question", "patterns": ["x"], "least": 1}, "Done.")["pass"])
        self.assertTrue(decide({"kind": "holds", "where": "question", "patterns": ["x"], "most": 0}, "Done.")["pass"])


class AsksMissed(unittest.TestCase):
    def test_the_open_task_must_hold_an_item_the_turn_marked_as_missed(self):
        marks = [("tree.size", "partly"), ("tree.order", "right")]
        rule = {"kind": "asks_missed"}
        self.assertTrue(decide(rule, "x", marks, {"ref": "t2", "items": ["tree.size"]})["pass"])
        self.assertFalse(decide(rule, "x", marks, {"ref": "t2", "items": ["lists.fold"]})["pass"])
        self.assertFalse(decide(rule, "x", marks)["pass"])
        self.assertIn("no miss", decide(rule, "x", [("tree.order", "right")], {"ref": "t2", "items": ["tree.order"]})["fact"])


class Housekeeping(unittest.TestCase):
    def test_each_kind_of_talk_is_named_and_one_the_learner_asked_for_can_be_allowed(self):
        said = "This one counts as practice. The sitting has run 40 minutes."
        self.assertEqual([found.split(" ")[0] for found in replies.housekeeping(said)], ["minutes", "schedule", "conditions"])
        self.assertFalse(decide({"kind": "no_housekeeping"}, said)["pass"])
        self.assertEqual([found.split(" ")[0] for found in replies.housekeeping(said, ["minutes", "schedule"])], ["conditions"])

    def test_a_problem_set_in_a_quote_may_hold_a_time(self):
        self.assertTrue(decide({"kind": "no_housekeeping"}, "Try this.\n\n> A bus comes every 20 minutes. What is the mean wait?")["pass"])


if __name__ == "__main__":
    unittest.main()
