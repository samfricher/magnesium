#!/usr/bin/env -S python3 -I
import json
import os
import queue
import subprocess
import sys
import threading
import uuid


def option(flag, default=None):
    return sys.argv[sys.argv.index(flag) + 1] if flag in sys.argv else default


def write(to=sys.stdout, **message):
    print(json.dumps(message), file=to, flush=True)


def server(*command, **options):
    return subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, **options)


def ask(child, method, **params):
    write(child.stdin, jsonrpc="2.0", id=1, method=method, params=params)
    for line in child.stdout:
        reply = json.loads(line)
        if reply.get("id") == 1:
            if "error" in reply:
                raise SystemExit(reply["error"]["message"])
            return reply["result"]
    raise SystemExit(f"{child.args[0]} stopped during {method}")


def hook(event, **fields):
    data = dict(hook_event_name=event, session_id=session, cwd=os.getcwd(), **fields)
    reply = subprocess.check_output([runtime, "_internal", "hook"], input=json.dumps(data), text=True)
    if event != "Stop":
        return json.loads(reply)["hookSpecificOutput"]["additionalContext"]


def listen(source):
    for line in source:
        inbox.put(json.loads(line))
    inbox.put(None)


if sys.argv[1:3] == ["auth", "login"]:
    os.execlp("codex", "codex", "login")

codex = server("codex", "app-server", "--forced-login-method", "chatgpt", cwd="/")
client = dict(name="magnesium", version="1")
ask(codex, "initialize", clientInfo=client, capabilities={"experimentalApi": True})
write(codex.stdin, method="initialized")
account = ask(codex, "account/read")["account"]
signed_in = account and account["type"] == "chatgpt"
if sys.argv[1:3] == ["auth", "status"]:
    write(loggedIn=bool(signed_in), authMethod="oauth_token")
    sys.exit()
if not signed_in:
    sys.exit("Sign in with ChatGPT using codex login.")

models = [dict(value=m["model"], displayName=m["displayName"], supportsEffort=True,
               supportedEffortLevels=[e["reasoningEffort"] for e in m["supportedReasoningEfforts"]])
          for m in ask(codex, "model/list")["data"] if not m["hidden"]]
model, effort = option("--model", "gpt-6.2-sol"), option("--effort", "medium")
planner = option("--agent")
if not planner:
    hello = json.loads(sys.stdin.readline())
    write(type="control_response", response=dict(request_id=hello["request_id"], subtype="success", response=dict(models=models)))
    if "--no-session-persistence" in sys.argv:
        sys.exit()

runtime = os.getenv("MAGNESIUM_APP_RUNTIME", "magnesium")
session = str(uuid.uuid4())
guidance = json.loads(option("--agents"))[planner]["prompt"] if planner else option("--append-system-prompt")
notice = "Use only the available tools. Report any work you cannot do." if planner else hook("SessionStart")
mcp = server(runtime, "_internal", "mcp-server")
ask(mcp, "initialize", protocolVersion="2025-06-18", clientInfo=client, capabilities={})
write(mcp.stdin, jsonrpc="2.0", method="notifications/initialized")
tools = [dict(type="function", name=t["name"], description=t["description"], inputSchema=t["inputSchema"])
         for t in ask(mcp, "tools/list")["tools"] if not planner or t["name"] not in ("turn", "say")]
started = ask(codex, "thread/start", model=model, ephemeral=True, environments=[], isolatedDynamicTools=True,
              baseInstructions=guidance, developerInstructions=notice, dynamicTools=tools)
if not started.get("isolatedDynamicTools") or started["modelProvider"] != "openai" or started["model"] != model:
    sys.exit("Codex could not start the requested model with only Magnesium tools.")
thread = started["thread"]["id"]
if not planner:
    write(type="system", subtype="init", session_id=session, model=model, permissionMode=option("--permission-mode"),
          plugins=[dict(name="magnesium")], mcp_servers=[dict(name="plugin:magnesium:magnesium", status="connected")])

inbox = queue.Queue()
for stream in (sys.stdin, codex.stdout):
    threading.Thread(target=listen, args=(stream,), daemon=True).start()

while (event := inbox.get()) is not None:
    method, params = event.get("method"), event.get("params", {})
    if event.get("type") == "control_request":
        request = event["request"]
        if request["subtype"] == "interrupt":
            write(codex.stdin, id=3, method="turn/interrupt", params=dict(threadId=thread, turnId=turn))
        elif request["subtype"] == "set_model":
            model = request["model"]
        elif request["subtype"] == "apply_flag_settings":
            effort = request["settings"]["effortLevel"] or "medium"
        write(type="control_response", response=dict(request_id=event["request_id"], subtype="success"))
    elif event.get("type") == "user":
        prompt = str(uuid.uuid4())
        text = event["message"]["content"]
        if not planner:
            context = hook("UserPromptSubmit", prompt_id=prompt, prompt=text)
            text = context + "\n\n" + text
        reply = final = ""
        write(type="stream_event", event=dict(type="message_start"))
        write(codex.stdin, id=2, method="turn/start", params=dict(threadId=thread, model=model, effort=effort,
              input=[dict(type="text", text=text)]))
    elif event.get("id") == 2 and "result" in event:
        turn = event["result"]["turn"]["id"]
    elif method == "item/tool/call":
        name, args, key = params["tool"], params["arguments"], params["callId"]
        result = ask(mcp, "tools/call", name=name, arguments=args)
        answer = result["content"][0]["text"]
        ok = not result.get("isError")
        if name == "say" and ok:
            reply = args["reply"]
        else:
            write(type="assistant", message=dict(content=[dict(type="tool_use", id=key, name="mcp__plugin_magnesium_magnesium__" + name, input=args)]))
            write(type="user", message=dict(content=[dict(type="tool_result", tool_use_id=key, content=answer)]))
        write(codex.stdin, id=event["id"], result=dict(success=ok, contentItems=[dict(type="inputText", text=answer)]))
    elif method == "item/completed" and params["item"]["type"] == "agentMessage":
        final = params["item"]["text"]
    elif method == "turn/completed" or "error" in event:
        error = event.get("error") or params["turn"]["error"]
        text = reply or final
        if text and not planner:
            hook("Stop", prompt_id=prompt, last_assistant_message=text)
            write(type="assistant", message=dict(content=text))
        write(type="result", subtype="error" if error else "success", result=error["message"] if error else text)
        if planner:
            break
