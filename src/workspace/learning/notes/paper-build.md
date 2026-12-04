# Note: build a paper

Build a practice paper or mock when a block of the plan names one, or when the learner asks. A paper samples the map. Its marks are worth only as much as its questions cover the course.

## Choose the questions

1. `course_map read` with the target states which items were never asked and which have no blank-page pass. For each candidate problem, it counts the items the problem uses.
2. Take the instructor's own exercises and past questions first, posed whole: as the source poses them, or in a new setting (the source's form with one thing changed). The traces on the map show what a new setting looks like in this course.
3. Write a problem of your own only for an item that no listed problem asks.
4. Before full papers, give small sets in lecture order. A full paper early only measures what has not been taught yet.

Three shapes resist pattern matching. Every mock has one of each:
- **Give the result, ask the reason.** "Var(3X) is 9 Var(X), not 3 Var(X). Why?" A given result earns marks only for a correct reason.
- **Two look-alikes, one difference.** Two problems that look the same but need different methods: which method each needs, and what decides it.
- **Break one assumption.** Drop one condition of a method and ask which step fails, with a counterexample.

A stretch question beyond scope is labelled, and scored apart.

## The paper and its key

- **Format.** Use whatever renders best: LaTeX for mathematics, Markdown with runnable keys for code, or HTML.
- **The paper's instructions.** It tells the learner to write `?` instead of looking anything up, and S (sure), U (unsure) or G (guess) after each answer. That keeps the paper an unaided baseline, and the letters show where they are wrong and sure.
- **A separate key**, holding:
  - a mark scheme with half-credit rules;
  - one `Items:` line per question, naming the map items it uses, the item it comes from first, such as `Items: lec05.4, w5-list.6.63`;
  - a check of the key by a method it names, where one exists: compile it, run tests, or check the numbers.
- **The map.** Write each paper's questions to it as task items: kind task, a ref such as `mocka.q2`, and use links. Name the paper in its block.
- **Rendering.** Render the paper and the key to images and look at them before giving them. No line may be cut off at the page edge. Rewrite a line that cannot break, and build again.

When you give the paper, set it as the reply's task in `turn`, with every item it uses.
