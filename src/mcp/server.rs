use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities,
    ServerInfo, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::catalog::{TOOLS, get_tool, structured};
use crate::adapter::{self, Refusal};
use crate::request::{OperationCancellation, enter_request_cancellation};
use crate::retrieval;
use crate::workspace::Workspace;

const CALLS_AT_ONCE: usize = 8;

fn failed(text: impl Into<String>) -> CallToolResponse {
    CallToolResult::error(vec![ContentBlock::text(text)]).into()
}

fn succeeded(name: &str, value: &Value) -> CallToolResponse {
    let mut result = CallToolResult::success(vec![ContentBlock::text(value.to_string())]);
    result.structured_content = structured(name, value);
    result.into()
}

struct RaiseOnDrop(Arc<AtomicBool>);

impl Drop for RaiseOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct MagnesiumServer {
    calls: Semaphore,
}

impl ServerHandler for MagnesiumServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("magnesium", env!("CARGO_PKG_VERSION")))
            .with_instructions(format!(
                "Magnesium tools self-gate on the nearest initialized {} workspace.",
                crate::workspace::CONTROL_DIR
            ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let _place = tokio::select! {
            biased;
            () = context.ct.cancelled() => {
                return Ok(failed("Magnesium could not invoke tool: request_cancelled: queued work did not start"));
            }
            place = self.calls.acquire() => place,
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let _raise = RaiseOnDrop(Arc::clone(&cancelled));
        let cancellation = OperationCancellation::with_flag(Arc::clone(&cancelled));
        let mut answer = tokio::task::spawn_blocking(move || {
            answer(
                &request.name,
                Value::Object(request.arguments.unwrap_or_default()),
                &cancellation,
            )
        });
        let answered = tokio::select! {
            answered = &mut answer => answered,
            () = context.ct.cancelled() => {
                cancelled.store(true, Ordering::Relaxed);
                answer.await
            }
        };
        Ok(answered.unwrap_or_else(|_| {
            failed(
                "Magnesium could not join blocking tool call: blocking tool worker was cancelled",
            )
        }))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools =
            ListToolsResult::with_all_items(TOOLS.into_iter().filter_map(get_tool).collect());
        Ok(match context.protocol_version() {
            Some(version) if version >= ProtocolVersion::V_2026_07_28 => {
                tools.with_ttl_ms(0).with_cache_scope(CacheScope::Private)
            }
            _ => tools,
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        get_tool(name)
    }
}

fn answer(name: &str, arguments: Value, cancellation: &OperationCancellation) -> CallToolResponse {
    let _scope = enter_request_cancellation(cancellation);
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            return failed(format!(
                "Magnesium could not determine current directory: {error}"
            ));
        }
    };
    if name != "context" && adapter::helpers::resolve_workspace(&cwd).is_err() {
        let unusable = json!({
            "active": false,
            "outcome": "inactive",
            "reason": "workspace_route_invalid",
            "retryable": false,
            "message": "The study folder's record could not be opened",
            "recovery": "Inspect the initialized workspace and its record",
        });
        return failed(unusable.to_string());
    }
    if cancellation.is_cancelled() {
        return failed("Magnesium could not invoke tool: request_cancelled: work did not start");
    }
    match invoke(&cwd, name, arguments) {
        Ok(value) => succeeded(name, &value),
        Err(Refusal::Off) => failed(adapter::OFF),
        Err(Refusal::Failed(error)) => {
            failed(format!("Magnesium could not invoke {name}: {error}"))
        }
    }
}

fn invoke(cwd: &Path, name: &str, arguments: Value) -> Result<Value, Refusal> {
    let workspace = Workspace::discover(cwd).ok().flatten();
    let host = adapter::gate(workspace.as_ref(), name)?;
    if let Some(workspace) = &workspace {
        rescan_once(workspace);
    }
    let value = adapter::dispatch(cwd, name, arguments, &host)?;
    if let Some(workspace) = workspace
        && name == "search_sources"
    {
        retrieval::catch_up::schedule(workspace.root(), false);
    }
    Ok(value)
}

fn rescan_once(workspace: &Workspace) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if retrieval::background_indexing_on() && !DONE.swap(true, Ordering::Relaxed) {
        retrieval::catch_up::start(workspace.root());
    }
}

pub(crate) fn run() -> ExitCode {
    if let Ok(Some(workspace)) = Workspace::here()
        && adapter::gate(Some(&workspace), "context").is_ok()
    {
        rescan_once(&workspace);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("the tool server's runtime starts");
    let served = runtime.block_on(serve());
    retrieval::catch_up::shutdown();
    if let Err(error) = served {
        eprintln!("Magnesium MCP server failed: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve() -> Result<(), String> {
    let server = MagnesiumServer {
        calls: Semaphore::new(CALLS_AT_ONCE),
    };
    server
        .serve((tokio::io::stdin(), tokio::io::stdout()))
        .await
        .map_err(|error| error.to_string())?
        .waiting()
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}
