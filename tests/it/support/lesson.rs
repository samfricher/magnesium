use super::mcp::McpClient;
use super::{TestEnvironment, spawn_hook, v2};
use chrono::{Days, Local, NaiveDate, NaiveTime, TimeZone};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MINUTE: i64 = 60_000;

pub(crate) struct Lesson {
    pub(crate) e: Rc<TestEnvironment>,
    window: bool,
    lesson: &'static str,
    id: Cell<&'static str>,
    server: RefCell<Option<(McpClient, u64)>>,
    now: Cell<i64>,
    sent: Cell<u32>,
}

pub(crate) fn noon_of(day: NaiveDate) -> i64 {
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
    let noon = Local.from_local_datetime(&day.and_time(noon));
    noon.unwrap().timestamp_millis()
}

pub(crate) fn first_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, 11).unwrap()
}

pub(crate) fn task(items: &[&str]) -> Value {
    json!({"explained": [], "task": {"ref": items[0], "items": items, "posed": "as_source"}})
}

pub(crate) fn marked(item: &str, mark: &str) -> Value {
    json!({"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed"})
}

pub(crate) fn with(mut value: Value, more: Value) -> Value {
    for (name, field) in more.as_object().unwrap() {
        value[name] = field.clone();
    }
    value
}

impl Lesson {
    fn begin(window: bool) -> Self {
        let lesson = Self {
            e: Rc::new(TestEnvironment::new()),
            window,
            lesson: "lesson",
            id: Cell::new("lesson"),
            server: RefCell::new(None),
            now: Cell::new(noon_of(first_day())),
            sent: Cell::new(0),
        };
        lesson.set_clock();
        v2::init(&lesson.e);
        lesson
    }

    pub(crate) fn new() -> Self {
        Self::begin(false)
    }

    pub(crate) fn in_the_window() -> Self {
        Self::begin(true)
    }

    pub(crate) fn beside(other: &Self, lesson: &'static str) -> Self {
        Self {
            e: other.e.clone(),
            window: other.window,
            lesson,
            id: Cell::new(lesson),
            server: RefCell::new(None),
            now: Cell::new(other.now.get()),
            sent: Cell::new(100),
        }
    }

    pub(crate) fn opens_the_window(&mut self) {
        self.window = true;
        self.server.replace(None);
    }

    pub(crate) fn mapped(map: Value) -> Self {
        let lesson = Self::new();
        lesson.tool("course_map", with(json!({"action": "write"}), map));
        lesson
    }

    fn set_clock(&self) {
        let ahead = self.now.get() - Local::now().timestamp_millis();
        std::fs::write(self.e.root.join("ahead"), ahead.to_string()).unwrap();
    }

    pub(crate) fn wait(&self, minutes: i64) {
        self.now.set(self.now.get() + minutes * MINUTE);
        self.set_clock();
    }

    pub(crate) fn days(&self, days: u64) {
        let day = Local.timestamp_millis_opt(self.now.get()).unwrap();
        let day = day.date_naive().checked_add_days(Days::new(days)).unwrap();
        self.now.set(noon_of(day));
        self.set_clock();
    }

    pub(crate) fn today(&self) -> NaiveDate {
        let now = Local.timestamp_millis_opt(self.now.get()).unwrap();
        now.date_naive()
    }

    pub(crate) fn moves_to(&self, conversation: &'static str) {
        self.id.set(conversation);
        self.server.replace(None);
    }

    fn variables(&self) -> Vec<(&str, &str)> {
        let mut variables = vec![("CLAUDE_CODE_SESSION_ID", self.id.get())];
        if self.window {
            variables.push(("MAGNESIUM_SURFACE", "window"));
            if self.id.get() != self.lesson {
                variables.push(("MAGNESIUM_LESSON", self.lesson));
            }
        }
        variables
    }

    fn hook(&self, event: &str, more: Value) -> Value {
        let prompt = format!("p{}", self.sent.get());
        let input = with(
            json!({"session_id": self.id.get(), "prompt_id": prompt}),
            more,
        );
        let output = spawn_hook(&self.e, event, input, &self.variables());
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    }

    fn told(&self, event: &str, more: Value) -> String {
        let told = self.hook(event, more);
        let told = &told["hookSpecificOutput"]["additionalContext"];
        told.as_str().unwrap_or_default().to_owned()
    }

    fn started(&self, source: &str) -> String {
        self.told("SessionStart", json!({"source": source}))
    }

    pub(crate) fn starts(&self) -> String {
        self.started("startup")
    }

    pub(crate) fn compacts(&self) -> String {
        self.started("compact")
    }

    pub(crate) fn says(&self, text: &str) -> String {
        self.sent.set(self.sent.get() + 1);
        self.told("UserPromptSubmit", json!({"prompt": text}))
    }

    pub(crate) fn says_while_the_tutor_works(&self, text: &str) -> String {
        self.told(
            "UserPromptSubmit",
            json!({"hook_event_name": "UserPromptSubmit", "prompt": text}),
        )
    }

    pub(crate) fn replies(&self, text: &str) {
        self.hook(
            "Stop",
            json!({"stop_hook_active": false, "last_assistant_message": text}),
        );
    }

    pub(crate) fn stops(&self, last: &str, said: &[&str], transcript: &[Value]) {
        let path = self.e.root.join("transcript.jsonl");
        let lines: Vec<String> = transcript.iter().map(Value::to_string).collect();
        std::fs::write(&path, lines.join("\n")).unwrap();
        self.hook(
            "Stop",
            json!({"stop_hook_active": false, "last_assistant_message": last, "said": said, "transcript_path": path}),
        );
    }

    pub(crate) fn try_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        let mut server = self.server.borrow_mut();
        let (client, id) = server.get_or_insert_with(|| {
            let mut client = McpClient::spawn(&self.e, &self.variables());
            client.initialize();
            (client, 1)
        });
        *id += 1;
        client.try_call(*id, name, arguments)
    }

    pub(crate) fn tool(&self, name: &str, arguments: Value) -> Value {
        self.try_tool(name, arguments).unwrap()
    }

    pub(crate) fn try_turn(&self, mut request: Value) -> Result<Value, String> {
        if self.sent.get() == 0 && request.get("learner_text").is_none() {
            request["learner_text"] = json!("my words");
        }
        self.try_tool("turn", request)
    }

    pub(crate) fn turn(&self, request: Value) -> Value {
        self.try_turn(request).unwrap()
    }

    pub(crate) fn refused(&self, request: Value) -> String {
        self.try_turn(request).unwrap_err()
    }

    pub(crate) fn teaches(&self, reply: Value) -> Value {
        self.turn(json!({"message": "talk", "reply": reply}))
    }

    pub(crate) fn asks(&self, items: &[&str]) -> Value {
        self.teaches(task(items))
    }

    pub(crate) fn answers(&self, answer: Value) -> Value {
        self.turn(json!({"message": "answer", "answers": [answer]}))
    }

    pub(crate) fn answers_alone(&self, item: &str, mark: &str) -> String {
        self.asks(&[item]);
        self.wait(5);
        self.answers(marked(item, mark));
        self.outcome(item)
    }

    pub(crate) fn rows(&self, sql: &str) -> Vec<Vec<Value>> {
        let found = self.tool("record", json!({"action": "query", "sql": sql}));
        serde_json::from_value(found["rows"].clone()).unwrap()
    }

    pub(crate) fn outcome(&self, item: &str) -> String {
        let found = self.rows(&format!(
            "SELECT outcome FROM marks WHERE item = '{item}' ORDER BY answer_no DESC LIMIT 1"
        ));
        found[0][0].as_str().unwrap().to_owned()
    }

    pub(crate) fn prints(&self, arguments: &[&str]) -> String {
        let output = self.e.command().args(arguments).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    pub(crate) fn read(&self, arguments: &[&str]) -> Value {
        serde_json::from_str(&self.prints(arguments)).unwrap()
    }

    pub(crate) fn plan(&self, item: &str) -> Value {
        let schedule = self.read(&["schedule"]);
        let items = schedule["items"].as_array().unwrap();
        let found = items.iter().find(|row| row["item"] == item);
        found.cloned().unwrap_or_default()
    }

    pub(crate) fn passes(&self, item: &str) -> usize {
        self.plan(item)["pass_days"].as_array().unwrap().len()
    }

    pub(crate) fn due_in(&self, item: &str) -> i64 {
        let due: NaiveDate = self.plan(item)["due"].as_str().unwrap().parse().unwrap();
        (due - self.today()).num_days()
    }

    pub(crate) fn line(&self) -> Vec<String> {
        let schedule = self.read(&["schedule"]);
        let queue = schedule["sitting"]["queue"].as_array().unwrap();
        let word = |row: &Value, name: &str| row[name].as_str().unwrap().to_owned();
        let entry = |row| format!("{} {}", word(row, "why"), word(row, "item"));
        queue.iter().map(entry).collect()
    }
}

fn item(kind: &str, reference: &str) -> Value {
    json!({"kind": kind, "title": reference.to_uppercase(), "ref": reference})
}

fn test_in(days: u64) -> Value {
    let at = first_day().checked_add_days(Days::new(days)).unwrap();
    json!({"label": "Midterm", "at": format!("{at} 14:00")})
}

pub(crate) fn course(days: u64, items: &[(&str, &str)], more: Value) -> Lesson {
    let scope: Vec<Value> = items
        .iter()
        .map(|(_, name)| json!({"ref": format!("outline.{name}"), "state": "in"}))
        .collect();
    let items: Vec<Value> = items.iter().map(|(kind, name)| item(kind, name)).collect();
    let map = json!({"target": "m", "facts": test_in(days), "items": items, "scope": scope});
    Lesson::mapped(with(map, more))
}
