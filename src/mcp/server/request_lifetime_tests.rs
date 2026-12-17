use super::*;
use serde_json::{Value, json};
use std::sync::Condvar;
use std::time::Duration;

struct TestTransport {
    incoming: tokio::sync::mpsc::Receiver<RxJsonRpcMessage<RoleServer>>,
    outgoing: tokio::sync::mpsc::Sender<TxJsonRpcMessage<RoleServer>>,
}
impl rmcp::transport::Transport<RoleServer> for TestTransport {
    type Error = io::Error;
    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let outgoing = self.outgoing.clone();
        async move {
            outgoing
                .send(message)
                .await
                .map_err(|_| io::Error::other("test transport closed"))
        }
    }
    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        self.incoming.recv().await
    }
    async fn close(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}
struct Fixture {
    root: std::path::PathBuf,
    workspace: crate::workspace::Workspace,
    host: crate::message::HostContext,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::ids::new_id("mcp-request-lifetime").unwrap());
        std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
        std::fs::write(
            root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
            "schema_version = 1\nworkspace_id = \"mcp-lifetime\"\n",
        )
        .unwrap();
        let workspace = crate::workspace::Workspace::discover(&root)
            .unwrap()
            .unwrap();
        let host = crate::adapter::host_context(
            &crate::adapter::HostIdentity::claude("mcp-lifetime-thread").unwrap(),
        );
        crate::record::open_lesson(&workspace, &host).unwrap();
        crate::adapter::host::turn_on(&workspace, &host.host_thread_id).unwrap();
        Self {
            root,
            workspace,
            host,
        }
    }
    fn server(&self, hook: RequestCheckpoint) -> MagnesiumServer {
        MagnesiumServer {
            identity: InvocationIdentity {
                plugin_version: Some(env!("CARGO_PKG_VERSION").into()),
                protocol_version: Some("2".into()),
            },
            bound_root: Some(self.root.clone()),
            hooks: Some(Arc::new(TestRequestHooks {
                cwd: self.root.clone(),
                host: Some(self.host.clone()),
                checkpoint: hook,
            })),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}
fn request(name: &str, arguments: Value) -> CallToolRequestParams {
    serde_json::from_value(json!({"name":name,"arguments":arguments})).unwrap()
}
fn context(peer: &rmcp::service::Peer<RoleServer>, id: i64) -> RequestContext<RoleServer> {
    RequestContext::new(rmcp::model::RequestId::Number(id), peer.clone())
}
type ServedFixture = (
    rmcp::service::RunningService<RoleServer, MagnesiumServer>,
    tokio::sync::mpsc::Sender<RxJsonRpcMessage<RoleServer>>,
    tokio::sync::mpsc::Receiver<TxJsonRpcMessage<RoleServer>>,
);

fn serve(server: MagnesiumServer) -> ServedFixture {
    let (incoming, rx) = tokio::sync::mpsc::channel(32);
    let (tx, outgoing) = tokio::sync::mpsc::channel(32);
    let info = serde_json::from_value(json!({"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test-client","version":"test"}})).unwrap();
    (
        rmcp::service::serve_directly(
            server,
            TestTransport {
                incoming: rx,
                outgoing: tx,
            },
            Some(info),
        ),
        incoming,
        outgoing,
    )
}
fn turn() -> CallToolRequestParams {
    request(
        "turn",
        json!({"message": "talk", "learner_text": "independent raw input"}),
    )
}
fn kept(fixture: &Fixture) -> (i64, i64) {
    crate::record::store::open(&fixture.workspace)
        .unwrap()
        .query_row(
            "SELECT (SELECT count(*) FROM turns), (SELECT count(*) FROM messages)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}
fn response_json(response: CallToolResponse) -> Value {
    serde_json::to_value(rmcp::model::ServerResult::from(response)).unwrap()
}

#[derive(Default)]
struct Gate {
    open: std::sync::Mutex<bool>,
    changed: Condvar,
}
impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}
struct Release(Arc<Gate>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn saturated_ordinary_handlers_do_not_delay_async_frames() {
    let _serial = super::runtime_bounds_tests::SERIAL
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    runtime().block_on(async {
        let gate = Arc::new(Gate::default());
        let _release = Release(gate.clone());
        let (entered, mut entered_rx) = tokio::sync::mpsc::unbounded_channel();
        let hook = Arc::new(move |name: &str, phase| {
            if name == "sources" && phase == "routing" {
                entered.send(()).unwrap();
                gate.wait();
            }
        });
        let (service, incoming, mut outgoing) = serve(fixture.server(hook));
        let server =
            Arc::new(fixture.server(service.service().hooks.as_ref().unwrap().checkpoint.clone()));
        let mut jobs = vec![];
        for id in 1..=8 {
            let server = server.clone();
            let context = context(service.peer(), id);
            jobs.push(tokio::spawn(async move {
                server
                    .call_tool(request("sources", json!({"action":"status"})), context)
                    .await
            }));
        }
        for _ in 0..8 {
            tokio::time::timeout(Duration::from_secs(2), entered_rx.recv())
                .await
                .unwrap()
                .unwrap();
        }
        assert_eq!(blocking_worker_available_permits(), 0);
        incoming
            .send(
                serde_json::from_value(json!({"jsonrpc":"2.0","id":100,"method":"tools/list"}))
                    .unwrap(),
            )
            .await
            .unwrap();
        let frame = tokio::time::timeout(Duration::from_secs(2), outgoing.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::to_value(frame).unwrap()["id"], 100);
        _release.0.release();
        for job in jobs {
            job.await.unwrap().unwrap();
        }
        assert_eq!(blocking_worker_available_permits(), 8);
    });
}

#[test]
fn cancelled_queued_handler_never_starts_ordinary_work() {
    let _serial = super::runtime_bounds_tests::SERIAL
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    runtime().block_on(async {
        let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = starts.clone();
        let (service, _incoming, _outgoing) = serve(fixture.server(Arc::new(move |_, phase| {
            if phase == "routing" {
                count.fetch_add(1, Ordering::Relaxed);
            }
        })));
        let mut permits = vec![];
        for _ in 0..8 {
            permits.push(blocking_worker_semaphore().acquire().await.unwrap());
        }
        let context = context(service.peer(), 1);
        let cancelled = context.ct.clone();
        let mut call = Box::pin(service.service().call_tool(turn(), context));
        std::future::poll_fn(|cx| {
            assert!(call.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        cancelled.cancel();
        let result = tokio::time::timeout(Duration::from_secs(2), call)
            .await
            .unwrap()
            .unwrap();
        assert!(
            response_json(result)
                .to_string()
                .contains("request_cancelled")
        );
        assert_eq!(starts.load(Ordering::Relaxed), 0);
        assert_eq!(kept(&fixture), (0, 0));
        drop(permits);
        assert_eq!(blocking_worker_available_permits(), 8);
    });
}

#[test]
fn a_turn_cancelled_before_it_starts_writes_nothing_and_one_already_running_is_kept_once() {
    let _serial = super::runtime_bounds_tests::SERIAL
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for (phase, written) in [("routing", false), ("dispatch", true)] {
        let fixture = Fixture::new();
        runtime().block_on(async {
            let gate = Arc::new(Gate::default());
            let _release = Release(gate.clone());
            let (entered, mut entered_rx) = tokio::sync::mpsc::unbounded_channel();
            let hook = Arc::new(move |_: &str, observed| {
                if observed == phase {
                    entered.send(()).unwrap();
                    gate.wait();
                }
            });
            let (service, _incoming, _outgoing) = serve(fixture.server(hook.clone()));
            let server = Arc::new(fixture.server(hook));
            let context = context(service.peer(), 1);
            let cancelled = context.ct.clone();
            let task = tokio::spawn(async move { server.call_tool(turn(), context).await });
            tokio::time::timeout(Duration::from_secs(2), entered_rx.recv())
                .await
                .unwrap()
                .unwrap();
            cancelled.cancel();
            while !task.is_finished() {
                tokio::task::yield_now().await;
                tokio::time::sleep(Duration::from_millis(20)).await;
                _release.0.release();
            }
            let reply = response_json(task.await.unwrap().unwrap()).to_string();
            if written {
                assert!(!reply.contains("request_cancelled"), "{reply}");
                assert_eq!(kept(&fixture), (1, 1));
                let again = fixture.server(Arc::new(|_, _| {}));
                let again = again
                    .call_tool(turn(), self::context(service.peer(), 2))
                    .await
                    .unwrap();
                let again = response_json(again).to_string();
                assert!(again.contains("replayed"), "{again}");
                assert_eq!(kept(&fixture), (1, 1));
            } else {
                assert!(reply.contains("request_cancelled"), "{reply}");
                assert_eq!(kept(&fixture), (0, 0));
            }
        });
    }
}

#[cfg(unix)]
#[test]
fn canonical_connection_binding_rejects_retargeted_root_symlink() {
    let _serial = super::runtime_bounds_tests::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let first = Fixture::new();
    let second = Fixture::new();
    let link = first.root.join("bound-root");
    std::os::unix::fs::symlink(&first.root, &link).unwrap();
    let pinned = pin_binding(Some(link.clone()));
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&second.root, &link).unwrap();
    runtime().block_on(async {
        let mut server = second.server(Arc::new(|_, _| {}));
        server.bound_root = pinned;
        let (service, _incoming, _outgoing) = serve(server);
        let reply = service
            .service()
            .call_tool(turn(), context(service.peer(), 1))
            .await
            .unwrap();
        assert!(
            response_json(reply)
                .to_string()
                .contains("workspace_route_invalid")
        );
        assert_eq!(kept(&first), (0, 0));
        assert_eq!(kept(&second), (0, 0));
    });
}
