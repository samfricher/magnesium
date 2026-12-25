use super::mcp::McpClient;
use super::{
    TestEnvironment, run_hook, run_hook_for_the_windows_engine, run_hook_in_window_with, v2,
};
use chrono::{Days, Local, NaiveDate, NaiveTime, TimeZone};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MINUTE: i64 = 60_000;

pub struct Lesson {
    pub e: Rc<TestEnvironment>,
    window: bool,
    lesson: &'static str,
    id: Cell<&'static str>,
    server: RefCell<Option<(McpClient, u64)>>,
    now: Cell<i64>,
    sent: Cell<u32>,
}

pub fn noon_of(day: NaiveDate) -> i64 {
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
    let noon = Local.from_local_datetime(&day.and_time(noon));
    noon.unwrap().timestamp_millis()
}

pub fn first_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, 11).unwrap()
}

pub fn task(items: &[&str]) -> Value {
    json!({"explained": [], "task": {"ref": items[0], "items": items, "posed": "as_source"}})
}

pub fn marked(item: &str, mark: &str) -> Value {
    json!({"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed"})
}

pub fn with(mut value: Value, more: Value) -> Value {
    for (name, field) in more.as_object().unwrap() {
        value[name] = field.clone();
    }
    value
}

impl Lesson {
    fn begin(window: bool) -> Self {
        let lesson = Self {
            e: Rc::new(TestEnvironment::from_fixture("basic").unwrap()),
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

    pub fn new() -> Self {
        Self::begin(false)
    }

    pub fn in_the_window() -> Self {
        Self::begin(true)
    }

    pub fn beside(other: &Self, lesson: &'static str) -> Self {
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

    pub fn opens_the_window(&mut self) {
        self.window = true;
        self.server.replace(None);
    }

    pub fn mapped(map: Value) -> Self {
        let lesson = Self::new();
        lesson.tool("course_map", with(json!({"action": "write"}), map));
        lesson
    }

    fn set_clock(&self) {
        let ahead = self.now.get() - Local::now().timestamp_millis();
        std::fs::write(self.e.root.join("ahead"), ahead.to_string()).unwrap();
    }

    pub fn wait(&self, minutes: i64) {
        self.now.set(self.now.get() + minutes * MINUTE);
        self.set_clock();
    }

    pub fn days(&self, days: u64) {
        let day = Local.timestamp_millis_opt(self.now.get()).unwrap();
        let day = day.date_naive().checked_add_days(Days::new(days)).unwrap();
        self.now.set(noon_of(day));
        self.set_clock();
    }

    pub fn today(&self) -> NaiveDate {
        let now = Local.timestamp_millis_opt(self.now.get()).unwrap();
        now.date_naive()
    }

    pub fn moves_to(&self, conversation: &'static str) {
        self.id.set(conversation);
        self.server.replace(None);
    }

    fn variables(&self) -> Vec<(&str, &str)> {
        let mut variables = vec![("CLAUDE_CODE_SESSION_ID", self.id.get())];
        if self.window {
            variables.extend([("MAGNESIUM_SURFACE", "window"), ("MAGNESIUM_SESSION", "on")]);
            if self.id.get() != self.lesson {
                variables.push(("MAGNESIUM_LESSON", self.lesson));
            }
        }
        variables
    }

    fn hook(&self, event: &str, more: Value) -> Value {
        let prompt = format!("p{}", self.sent.get());
        let input =
            json!({"session_id": self.id.get(), "cwd": self.e.workspace, "prompt_id": prompt});
        let input = with(input, more);
        let output = match self.window {
            true => run_hook_in_window_with(&self.e, event, input, &self.variables()),
            false => run_hook(&self.e, event, input),
        };
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    }

    fn told(&self, event: &str, more: Value) -> String {
        let told = self.hook(event, more);
        let told = &told["hookSpecificOutput"]["additionalContext"];
        told.as_str().unwrap_or_default().to_owned()
    }

    fn started(&self, source: &str) -> String {
        let more = json!({"hook_event_name": "SessionStart", "source": source});
        self.told("session-start", more)
    }

    pub fn starts(&self) -> String {
        self.started("startup")
    }

    pub fn compacts(&self) -> String {
        self.started("compact")
    }

    pub fn says(&self, text: &str) -> String {
        self.sent.set(self.sent.get() + 1);
        self.told(
            "user-prompt-submit",
            json!({"hook_event_name": "UserPromptSubmit", "prompt": text}),
        )
    }

    pub fn says_while_the_tutor_works(&self, text: &str) -> String {
        self.told(
            "user-prompt-submit",
            json!({"hook_event_name": "UserPromptSubmit", "prompt": text}),
        )
    }

    pub fn says_to_the_windows_engine(&self, text: &str) -> String {
        self.sent.set(self.sent.get() + 1);
        let input = json!({"session_id": self.id.get(), "cwd": self.e.workspace, "hook_event_name": "UserPromptSubmit",
            "prompt": text, "prompt_id": format!("p{}", self.sent.get())});
        v2::context(&run_hook_for_the_windows_engine(
            &self.e,
            "user-prompt-submit",
            input,
        ))
    }

    pub fn replies(&self, text: &str) -> String {
        let shown = self.hook(
            "stop",
            json!({"hook_event_name": "Stop", "stop_hook_active": false, "last_assistant_message": text}),
        );
        shown["systemMessage"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn call(&self, name: &str, arguments: Value) -> Result<Value, String> {
        let mut server = self.server.borrow_mut();
        let (client, id) = server.get_or_insert_with(|| {
            let mut client = McpClient::spawn_claude(&self.e, &self.variables());
            client.initialize();
            (client, 1)
        });
        *id += 1;
        let params = json!({"name": name, "arguments": arguments});
        let result = client.request(*id, "tools/call", params)["result"].take();
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true {
            return Err(text.to_owned());
        }
        Ok(serde_json::from_str(text).unwrap())
    }

    pub fn try_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        self.call(name, arguments)
    }

    pub fn tool(&self, name: &str, arguments: Value) -> Value {
        self.call(name, arguments).unwrap()
    }

    pub fn try_turn(&self, mut request: Value) -> Result<Value, String> {
        if self.sent.get() == 0 && request.get("learner_text").is_none() {
            request["learner_text"] = json!("my words");
        }
        self.call("turn", request)
    }

    pub fn turn(&self, request: Value) -> Value {
        self.try_turn(request).unwrap()
    }

    pub fn refused(&self, request: Value) -> String {
        self.try_turn(request).unwrap_err()
    }

    pub fn teaches(&self, reply: Value) -> Value {
        self.turn(json!({"message": "talk", "reply": reply}))
    }

    pub fn asks(&self, items: &[&str]) -> Value {
        self.teaches(task(items))
    }

    pub fn answers(&self, answer: Value) -> Value {
        self.turn(json!({"message": "answer", "answers": [answer]}))
    }

    pub fn answers_alone(&self, item: &str, mark: &str) -> String {
        self.asks(&[item]);
        self.wait(5);
        self.answers(marked(item, mark));
        self.outcome(item)
    }

    pub fn rows(&self, sql: &str) -> Vec<Vec<Value>> {
        let found = self.tool("record", json!({"action": "query", "sql": sql}));
        serde_json::from_value(found["rows"].clone()).unwrap()
    }

    pub fn outcome(&self, item: &str) -> String {
        let found = self.rows(&format!(
            "SELECT outcome FROM marks WHERE item = '{item}' ORDER BY answer_no DESC LIMIT 1"
        ));
        found[0][0].as_str().unwrap().to_owned()
    }

    pub fn prints(&self, arguments: &[&str]) -> String {
        let output = self.e.command().args(arguments).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    pub fn read(&self, arguments: &[&str]) -> Value {
        let arguments: Vec<&str> = arguments.iter().copied().chain(["--json"]).collect();
        serde_json::from_str(&self.prints(&arguments)).unwrap()
    }

    pub fn plan(&self, item: &str) -> Value {
        let schedule = self.read(&["schedule"]);
        let items = schedule["items"].as_array().unwrap();
        let found = items.iter().find(|row| row["item"] == item);
        found.cloned().unwrap_or_default()
    }

    pub fn due_in(&self, item: &str) -> i64 {
        let due: NaiveDate = self.plan(item)["due"].as_str().unwrap().parse().unwrap();
        (due - self.today()).num_days()
    }

    pub fn line(&self) -> Vec<String> {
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

pub fn course(days: u64, items: &[(&str, &str)], more: Value) -> Lesson {
    let scope: Vec<Value> = items
        .iter()
        .map(|(_, name)| json!({"ref": format!("outline.{name}"), "state": "in"}))
        .collect();
    let items: Vec<Value> = items.iter().map(|(kind, name)| item(kind, name)).collect();
    let map = json!({"target": "m", "facts": test_in(days), "items": items, "scope": scope});
    Lesson::mapped(with(map, more))
}
