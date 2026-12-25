use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities,
    ServerInfo,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

use super::catalog::{TOOLS, get_tool};
use crate::adapter::{self, Refusal};
use crate::request::{OperationCancellation, enter_request_cancellation};
use crate::retrieval;
use crate::workspace::Workspace;

fn failed(text: impl Into<String>) -> CallToolResponse {
    CallToolResult::error(vec![ContentBlock::text(text)]).into()
}

struct RaiseOnDrop(Arc<AtomicBool>);

impl Drop for RaiseOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct MagnesiumServer;

impl ServerHandler for MagnesiumServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("magnesium", env!("CARGO_PKG_VERSION")))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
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
        Ok(answered
            .unwrap_or_else(|error| failed(format!("Magnesium crashed in this call: {error}"))))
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
}

fn answer(name: &str, arguments: Value, cancellation: &OperationCancellation) -> CallToolResponse {
    let _scope = enter_request_cancellation(cancellation);
    match invoke(name, arguments) {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]).into(),
        Err(Refusal::Off) => failed(adapter::OFF),
        Err(Refusal::Failed(error)) => {
            failed(format!("Magnesium could not invoke {name}: {error}"))
        }
    }
}

fn invoke(name: &str, arguments: Value) -> Result<Value, Refusal> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    if name != "context" {
        adapter::helpers::resolve_workspace(&cwd)?;
    }
    let workspace = Workspace::discover(&cwd).ok().flatten();
    let host = adapter::gate(workspace.as_ref(), name)?;
    if let Some(workspace) = &workspace {
        rescan_once(workspace);
    }
    let value = adapter::dispatch(&cwd, name, arguments, &host)?;
    if let Some(workspace) = workspace
        && name == "search_sources"
    {
        retrieval::worker::schedule(workspace.root());
    }
    Ok(value)
}

fn rescan_once(workspace: &Workspace) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if retrieval::background_indexing_on() && !DONE.swap(true, Ordering::Relaxed) {
        retrieval::worker::start(workspace.root());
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
    retrieval::worker::shutdown();
    if let Err(error) = served {
        eprintln!("Magnesium MCP server failed: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve() -> Result<(), String> {
    MagnesiumServer
        .serve((tokio::io::stdin(), tokio::io::stdout()))
        .await
        .map_err(|error| error.to_string())?
        .waiting()
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}
