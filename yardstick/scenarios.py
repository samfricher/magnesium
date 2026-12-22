from __future__ import annotations

from dataclasses import dataclass, field, replace


@dataclass(frozen=True)
class Scenario:
    name: str
    story: str
    days: float = 7
    sittings: tuple[tuple[float, float], ...] = ((15, 90), (19, 90))
    diary: tuple[tuple[int, float, float], ...] = ()
    away: tuple[int, ...] = ()
    shows_up: float = 1.0
    cuts_short: float = 0.0
    level: float = 0.0
    fade: float = 1.0
    pace: float = 1.0
    known: float = 0.0
    weak: int = 0
    hints: float = 0.05
    solutions: float = 0.02
    guesses: float = 0.0
    peeks: float = 0.0
    sure: float = 0.0
    questions: float = 0.25
    disputes: float = 0.0
    slips: float = 0.1
    leaves_open: float = 0.05
    sets_aside: float = 0.0
    only_checks: bool = False
    answers_only: bool = False
    follows_up: float = 0.4
    teaches_first: float = 0.2
    patience: float | None = None
    events: tuple[tuple[int, str, float], ...] = field(default_factory=tuple)


def one(base: Scenario, name: str, story: str, **more) -> Scenario:
    return replace(base, name=name, story=story, **more)


STEADY = Scenario("steady", "A week to go, three hours a day, does what is asked")
SCENARIOS = [
    STEADY,
    one(STEADY, "long-term", "Four weeks to go, an hour every day", days=28, sittings=((19, 60),)),
    one(STEADY, "very-long", "Eight weeks to go, three half hours a week", days=56, sittings=((19, 30),), shows_up=0.45),
    one(STEADY, "as-it-went", "The days, hours and habits of the real run-up, from the course's own as_it_went"),
    one(STEADY, "checks-take-over", "Sends 'stop all review checks' after two and a half hours of checks and nothing new", days=4,
        sittings=((13, 180), (19, 150)), follows_up=0.7, patience=150),
    one(STEADY, "night-before", "Starts at 18:00 the evening before the test", days=0.8, sittings=((18, 300), (8, 90))),
    one(STEADY, "last-hour", "Opens the app 70 minutes before the test", days=0.05, sittings=((0, 70),)),
    one(STEADY, "falls-behind", "Two weeks to go, then does less than half the planned time", days=14, shows_up=0.6, cuts_short=0.5),
    one(STEADY, "races-ahead", "Quick and mostly right, twice the planned time each day", days=7, sittings=((10, 180), (15, 180)), level=2.0, pace=0.5),
    one(STEADY, "slow", "Every question takes twice as long", pace=2.0),
    one(STEADY, "stuck-on-one-topic", "Fine except for one topic that keeps going wrong", weak=1, level=0.6),
    one(STEADY, "weak-everywhere", "Starts from nothing", level=-1.5, days=10),
    one(STEADY, "already-strong", "Knows most of it before starting", known=0.7, level=1.0),
    one(STEADY, "forgets-overnight", "Right today, gone tomorrow", fade=2.5, days=10),
    one(STEADY, "skips-days", "Misses three days in the middle", days=10, away=(3, 4, 5)),
    one(STEADY, "comes-back", "Studies two days, gone ten, back for the last three", days=15, away=tuple(range(2, 12))),
    one(STEADY, "weekends-only", "Two long days a week for a month", days=28, sittings=((11, 240),), away=tuple(d for d in range(28) if d % 7 not in (5, 6))),
    one(STEADY, "asks-for-solutions", "Asks for the worked solution to nearly half the questions", solutions=0.45, hints=0.2),
    one(STEADY, "always-hints", "Takes a hint on most questions", hints=0.6),
    one(STEADY, "guesses", "Says it was a guess a third of the time", guesses=0.35, level=-0.5),
    one(STEADY, "sure-and-wrong", "Says 'sure' whatever happens", sure=0.9, level=-0.5),
    one(STEADY, "open-notes", "Answers with the notes open", peeks=0.8, level=1.0),
    one(STEADY, "disputes-marks", "Argues with a third of the lost marks", disputes=0.35),
    one(STEADY, "careless", "Knows the method, drops signs and steps", slips=0.7, level=0.5),
    one(STEADY, "questions-all-the-time", "Asks two questions for every answer", questions=2.0),
    one(STEADY, "leaves-mid-task", "Closes the window in the middle of a question", leaves_open=0.9, sittings=((15, 60), (19, 60))),
    one(STEADY, "never-retries", "Never redoes a miss on the spot, moves on", follows_up=0.0),
    one(STEADY, "skips-redos", "Says at the start: skip redos, only the plan's questions", patience=0),
    one(STEADY, "only-checks", "Asks for due checks only, after two normal days", events=((2, "only-checks", 1),)),
    one(STEADY, "answers-only", "Wants the answer key and no teaching", answers_only=True, teaches_first=0.0),
    one(STEADY, "sets-topics-aside", "Puts one question in five aside", sets_aside=0.2),
    one(STEADY, "test-moved-up", "Ten days to go, then the test moves to four days earlier", days=10, events=((3, "move-test", -4),)),
    one(STEADY, "test-moved-back", "Four days to go, then the test moves a week later", days=4, events=((3, "move-test", 7),)),
    one(STEADY, "past-midnight", "Studies from 23:00 to 03:00", days=5, sittings=((23, 240),)),
    one(STEADY, "many-short-visits", "Six visits of 15 minutes a day", sittings=tuple((h, 15) for h in (9, 11, 13, 16, 19, 22))),
    one(STEADY, "short-of-time", "Forty minutes a day for a five-day run-up", days=5, sittings=((19, 40),)),
    one(STEADY, "crams-then-rests", "Six hours a day for two days, then nothing until the test", days=7, sittings=((10, 180), (15, 180)), away=(2, 3, 4, 5, 6)),
]
BY_NAME = {s.name: s for s in SCENARIOS}
