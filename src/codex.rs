use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use serde_json::{Value, json};

use crate::adapter::{self, host::HostIdentity};
use crate::mcp::catalog::{OWN, TOOLS, get_tool};
use crate::workspace::{Workspace, instructions};
use crate::{hooks, ids};

type Result<T> = std::result::Result<T, String>;

struct Server {
    child: Child,
    input: ChildStdin,
    send: std::sync::mpsc::Sender<Value>,
    events: Receiver<Value>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start(program: &str) -> Result<Self> {
        let mut child = Command::new(program)
            .args(["app-server", "--forced-login-method", "chatgpt"])
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start Codex: {e}"))?;
        let input = child.stdin.take().ok_or("No Codex input")?;
        let out = child.stdout.take().ok_or("No Codex output")?;
        let (sender, events) = channel();
        let send = sender.clone();
        thread::spawn(move || {
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(event) = serde_json::from_str(&line)
                    && send.send(event).is_err()
                {
                    return;
                }
            }
            let _ = send.send(Value::Null);
        });
        let mut server = Self {
            child,
            input,
            events,
            send: sender,
        };
        server.ask("initialize", &json!({"clientInfo":{"name":"magnesium","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        server.send(&json!({"method":"initialized"}))?;
        Ok(server)
    }

    fn send(&mut self, data: &Value) -> Result<()> {
        writeln!(self.input, "{data}").map_err(|e| e.to_string())
    }

    fn next(&self) -> Result<Value> {
        self.events
            .recv()
            .ok()
            .filter(|v| !v.is_null())
            .ok_or_else(|| "Codex stopped. Check your installation and sign-in.".into())
    }

    fn ask(&mut self, method: &str, params: &Value) -> Result<Value> {
        self.send(&json!({"method":method,"params":params,"id":1}))?;
        loop {
            let mut event = self.next()?;
            if event["id"] == 1 {
                if let Some(error) = event["error"]["message"].as_str() {
                    return Err(error.to_owned());
                }
                return Ok(event["result"].take());
            }
        }
    }

    fn models(&mut self) -> Result<Vec<Value>> {
        let mut models = Vec::new();
        let mut params = json!({});
        loop {
            let page = self.ask("model/list", &params)?;
            models.extend(
                page["data"]
                    .as_array()
                    .ok_or("No Codex model list")?
                    .iter()
                    .cloned(),
            );
            if page["nextCursor"].is_null() {
                return Ok(models);
            }
            params["cursor"] = page["nextCursor"].clone();
        }
    }
}

fn option(model: &Value) -> Value {
    let efforts: Vec<_> = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| &e["reasoningEffort"])
        .collect();
    let mut row = json!({
        "value":model["model"], "displayName":model["displayName"],
        "description":model["description"], "supportsEffort":true, "supportedEffortLevels":efforts
    });
    if model["isDefault"] == true {
        row["resolvedModel"] = row["value"].take();
        row["value"] = "default".into();
    }
    row
}

fn tools(planner: bool) -> Vec<Value> {
    TOOLS.into_iter().filter(|name| !planner || !matches!(*name,"say"|"turn"))
        .filter_map(get_tool).map(|tool| json!({"type":"function","name":tool.name,"description":tool.description,"inputSchema":tool.input_schema})).collect()
}

pub(crate) fn run(program: &str, options: &str) -> Result<()> {
    let settings: Value = serde_json::from_str(options).map_err(|e| e.to_string())?;
    let mut server = Server::start(program)?;
    let signed_in = server.ask("account/read", &json!({}))?["account"]["type"] == "chatgpt";
    if settings == "status" {
        println!("{}", json!({"installed":true,"signed_in":signed_in}));
        return Ok(());
    }
    if !signed_in {
        return Err("Sign in with ChatGPT to use your subscription.".into());
    }
    let models = server.models()?;
    if settings == "models" {
        let options: Vec<_> = models
            .iter()
            .filter(|model| model["hidden"] != true)
            .map(option)
            .collect();
        println!("{}", json!({"models":options}));
        return Ok(());
    }
    let workspace = Workspace::needed_here()?;
    let session = ids::new_id("codex")?;
    let host = HostIdentity::new(&session)?.in_this_process();
    let planner = settings["planner"].as_str();
    let notice = if planner.is_some() {
        "Use only available tools. Report any work you cannot do.".to_owned()
    } else {
        format!(
            "{}\nOmit learner_text unless Magnesium says it could not keep the message. Use reply.task with reply.explained for a new question. Only include opening for due checks, as an array. If turn rejects a call, fix the arguments and retry before say.",
            hooks::notices::session_start(&workspace, &host)?
        )
    };
    let guidance = planner.map_or_else(
        || instructions::text(instructions::InstructionStage::Window),
        str::to_owned,
    );
    let started = server.ask("thread/start",&json!({"ephemeral":true,"environments":[],"isolatedDynamicTools":true,"model":settings["model"],
        "baseInstructions":guidance,"developerInstructions":notice,"dynamicTools":tools(planner.is_some())}))?;
    if started["isolatedDynamicTools"] != true
        || started["modelProvider"] != "openai"
        || (settings["model"].is_string() && started["model"] != settings["model"])
    {
        return Err("Update Codex or choose an available model. Codex could not start this model with only Magnesium tools.".into());
    }
    if planner.is_none() {
        println!(
            "{}",
            json!({"type":"system","subtype":"init","session_id":session,"model":started["model"]})
        );
    }
    let mut lesson = Lesson {
        workspace,
        host,
        planner: planner.is_some(),
        thread: started["thread"]["id"].clone(),
        models,
        model: started["model"].clone(),
        effort: settings["effort"].clone(),
        turn: Value::Null,
        prompt: String::new(),
        reply: String::new(),
        last: String::new(),
    };
    lesson.listen(&mut server)
}

struct Lesson {
    workspace: Workspace,
    host: HostIdentity,
    planner: bool,
    thread: Value,
    models: Vec<Value>,
    model: Value,
    effort: Value,
    turn: Value,
    prompt: String,
    reply: String,
    last: String,
}

impl Lesson {
    fn listen(&mut self, server: &mut Server) -> Result<()> {
        let send = server.send.clone();
        thread::spawn(move || {
            for line in std::io::stdin()
                .lock()
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(input) = serde_json::from_str::<Value>(&line)
                    && send.send(json!({"window":input})).is_err()
                {
                    return;
                }
            }
            let _ = send.send(json!({"close":true}));
        });
        loop {
            let event = server.next()?;
            let params = &event["params"];
            let input = &event["window"];
            if event["close"] == true {
                return Ok(());
            }
            if input["type"] == "user" {
                self.submit(
                    server,
                    input["message"]["content"]
                        .as_str()
                        .ok_or("Missing message")?,
                )?;
            } else if input["type"] == "control_request" {
                self.control(server, input)?;
            } else if event["id"] == 2 && event["result"].is_object() {
                self.turn = event["result"]["turn"]["id"].clone();
            } else if event["method"] == "item/tool/call" {
                self.tool(server, &event["id"], params)?;
            } else if event["method"] == "item/completed"
                && params["item"]["type"] == "agentMessage"
            {
                self.last = params["item"]["text"].as_str().unwrap_or_default().into();
            } else if event["method"] == "turn/completed"
                || (event["id"] == 2 && event["error"].is_object())
            {
                let error = event["error"]["message"]
                    .as_str()
                    .or_else(|| params["turn"]["error"]["message"].as_str());
                self.finish(error, params["turn"]["status"] == "interrupted");
                if self.planner {
                    return Ok(());
                }
            }
        }
    }

    fn submit(&mut self, server: &mut Server, text: &str) -> Result<()> {
        let input =
            json!([{"type":"text","text":text.strip_prefix("/magnesium:learn ").unwrap_or(text)}]);
        if self.planner && !self.turn.is_null() {
            return server.send(&json!({"id":3,"method":"turn/steer","params":{"threadId":self.thread,"expectedTurnId":self.turn,"input":input}}));
        }
        self.prompt = ids::new_id("prompt")?;
        self.reply.clear();
        self.last.clear();
        let effort = if self.effort.is_null() {
            self.models
                .iter()
                .find(|m| m["model"] == self.model)
                .map_or(&Value::Null, |m| &m["defaultReasoningEffort"])
        } else {
            &self.effort
        };
        let mut params =
            json!({"threadId":self.thread,"model":self.model,"effort":effort,"input":input});
        if !self.planner {
            let context =
                hooks::prompted(&self.workspace, &self.host, None, text, Some(&self.prompt));
            params["additionalContext"] =
                json!({"magnesium":{"kind":"application","value":context}});
        }
        println!(
            "{}",
            json!({"type":"stream_event","event":{"type":"message_start"}})
        );
        server.send(&json!({"method":"turn/start","id":2,"params":params}))
    }

    fn control(&mut self, server: &mut Server, input: &Value) -> Result<()> {
        let request = &input["request"];
        match request["subtype"].as_str() {
            Some("interrupt") if self.turn.is_null() => return Err("Stopped before Codex started the turn.".into()),
            Some("interrupt") => server.send(&json!({"id":3,"method":"turn/interrupt","params":{"threadId":self.thread,"turnId":self.turn}}))?,
            Some("set_model") => self.model = request["model"].clone(),
            Some("apply_flag_settings") => self.effort = request["settings"]["effortLevel"].clone(),
            _ => return Ok(()),
        }
        println!(
            "{}",
            json!({"type":"control_response","response":{"subtype":"success","request_id":input["request_id"]}})
        );
        Ok(())
    }

    fn tool(&mut self, server: &mut Server, id: &Value, call: &Value) -> Result<()> {
        let name = call["tool"].as_str().ok_or("Missing tool name")?;
        let args = &call["arguments"];
        let key = &call["callId"];
        if self.planner && matches!(name, "turn" | "say") {
            return Err("Only the tutor can record a turn.".into());
        }
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let result = adapter::dispatch(&cwd, name, args.clone(), &self.host.context());
        let ok = result.is_ok();
        let answer = result.map_or_else(
            |why| format!("Magnesium could not invoke {name}: {why}"),
            |value| value.to_string(),
        );
        if name == "say" {
            if ok {
                self.reply = args["reply"].as_str().unwrap_or_default().to_owned();
            }
        } else {
            let block =
                json!({"type":"tool_use","id":key,"name":format!("{OWN}{name}"),"input":args});
            println!(
                "{}",
                json!({"type":"assistant","message":{"content":[block]}})
            );
            let block = json!({"type":"tool_result","tool_use_id":key,"content":answer});
            println!("{}", json!({"type":"user","message":{"content":[block]}}));
        }
        server.send(&json!({"id":id,"result":{"success":ok,"contentItems":[{"type":"inputText","text":answer}]}}))
    }

    fn finish(&mut self, error: Option<&str>, interrupted: bool) {
        self.turn = Value::Null;
        let text = if self.reply.is_empty() {
            &self.last
        } else {
            &self.reply
        };
        if !self.planner && !text.is_empty() {
            println!("{}", json!({"type":"assistant","message":{"content":text}}));
            if let Err(why) = hooks::stopped(
                &self.workspace,
                &self.host,
                None,
                &self.prompt,
                Some(text),
                &[],
            ) {
                crate::diagnostics::record_hook_error(
                    &self.workspace,
                    "Stop",
                    &format!("HookProcessing: {why}"),
                );
            }
        }
        let empty = (text.is_empty() && !interrupted).then_some("Codex returned no reply.");
        let error = error.or(empty);
        let status = if error.is_some() { "error" } else { "success" };
        println!(
            "{}",
            json!({"type":"result","subtype":status,"result":error.unwrap_or(text)})
        );
    }
}
