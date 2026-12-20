//! `trinect mcp`: the MCP server the AI client starts, JSON-RPC 2.0 with
//! one message per line on standard input and output.
//!
//! It answers the protocol itself (`initialize`, `ping`, `tools/list`) and
//! passes each tool call to the open window. With the window closed only
//! `listar_conexoes` answers, from the catalog on disk.
//!
//! The protocol is small enough to speak with `serde_json`, already built:
//! the `rmcp` SDK would bring 23 crates more (schemars, darling, jiff…)
//! for the same three methods.

use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use super::channel::Client;
use super::{read_line, tools};
use crate::catalog::{self, Catalog};
use crate::i18n::{self, t};
use crate::prefs::{McpPrefs, Preferences};

/// Newest first; a client asking for another gets the newest.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

type Connect = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = io::Result<Client>> + Send>> + Send + Sync>;

pub fn run() -> ExitCode {
    let config_dir = crate::config_dir();
    let prefs = config_dir
        .as_ref()
        .map(|dir| Preferences::load(&dir.join(crate::PREFERENCES_FILE)).0)
        .unwrap_or_default();
    i18n::set_locale(i18n::Locale::of(prefs.language));
    if !prefs.mcp.enabled {
        eprintln!("{}", t!("mcp-off"));
        return ExitCode::FAILURE;
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let server = Server::new(config_dir, prefs.mcp, Arc::new(|| Box::pin(super::channel::connect())));
    match runtime.block_on(server.serve(tokio::io::stdin(), tokio::io::stdout())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

pub struct Server {
    config_dir: Option<PathBuf>,
    prefs: McpPrefs,
    /// The name for the notice in the window, from `initialize`.
    client: Mutex<Option<String>>,
    window: tokio::sync::Mutex<Option<Client>>,
    connect: Connect,
}

impl Server {
    pub fn new(config_dir: Option<PathBuf>, prefs: McpPrefs, connect: Connect) -> Arc<Self> {
        Arc::new(Self { config_dir, prefs, client: Mutex::new(None), window: Default::default(), connect })
    }

    /// Answers each request of `input` on `output` until `input` ends;
    /// calls run side by side, each answered when it ends.
    pub async fn serve(
        self: Arc<Self>,
        input: impl AsyncRead + Unpin,
        output: impl AsyncWrite + Unpin + Send + 'static,
    ) -> io::Result<()> {
        let (send, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let writer = tokio::spawn(async move {
            let mut output = output;
            while let Some(message) = outgoing.recv().await {
                let mut line = serde_json::to_vec(&message).expect("plain JSON");
                line.push(b'\n');
                output.write_all(&line).await?;
                output.flush().await?;
            }
            io::Result::Ok(())
        });
        let mut input = BufReader::new(input);
        let mut calls = tokio::task::JoinSet::new();
        while let Some(line) = read_line(&mut input).await? {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let message = match serde_json::from_slice::<Value>(&line) {
                Ok(message) => message,
                Err(_) => {
                    let _ = send.send(failure(Value::Null, PARSE_ERROR, t!("mcp-error-parse")));
                    continue;
                }
            };
            let (server, send) = (Arc::clone(&self), send.clone());
            calls.spawn(async move {
                if let Some(answer) = server.handle(message).await {
                    let _ = send.send(answer);
                }
            });
        }
        // The client closed its end: calls under way still answer, as a
        // client may close its input right after the last request.
        while calls.join_next().await.is_some() {}
        drop(send);
        writer.await.map_err(io::Error::other)?
    }

    /// The answer to one message; `None` for a notification or a reply.
    pub async fn handle(&self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // A reply to a request of the server: it sends none.
            return id
                .filter(|_| message.get("result").is_none() && message.get("error").is_none())
                .map(|id| failure(id, INVALID_REQUEST, t!("mcp-error-request")));
        };
        let id = id?;
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions() })),
            "tools/call" => self.call(&params).await,
            _ => Err((METHOD_NOT_FOUND, t!("mcp-error-method", method = method))),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, text)) => failure(id, code, text),
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let asked = params.get("protocolVersion").and_then(Value::as_str);
        let version = asked.filter(|asked| PROTOCOL_VERSIONS.contains(asked)).unwrap_or(PROTOCOL_VERSIONS[0]);
        *self.client.lock().expect("client name") = client_name(params.get("clientInfo"));
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "trinect", "title": "Trinect", "version": env!("CARGO_PKG_VERSION") },
            "instructions": t!("mcp-instructions"),
        })
    }

    async fn call(&self, params: &Value) -> Result<Value, (i64, String)> {
        let Some(tool) = params.get("name").and_then(Value::as_str) else {
            return Err((INVALID_PARAMS, t!("mcp-error-request")));
        };
        if !tools::known(tool) {
            return Err((INVALID_PARAMS, t!("mcp-error-tool", tool = tool)));
        }
        let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let Some(window) = self.window().await else {
            return Ok(match tool {
                tools::LIST_CONNECTIONS => self.list_from_disk(&arguments),
                _ => tools::error(t!("mcp-open-trinect")),
            });
        };
        match window.call(tool, arguments).await {
            Ok(result) => Ok(result),
            Err(error) => {
                log::debug!("mcp.call {tool}: {error}");
                Ok(tools::closed())
            }
        }
    }

    /// The channel to the window, opened at the first call that needs it
    /// and again after the window closed it; `None` while no window listens.
    async fn window(&self) -> Option<Client> {
        let mut window = self.window.lock().await;
        if let Some(open) = window.as_ref().filter(|open| !open.closed()) {
            return Some(open.clone());
        }
        let opened = (self.connect)().await.ok()?;
        let name = self.client.lock().expect("client name").clone().unwrap_or_default();
        opened.hello(&name).await.ok()?;
        *window = Some(opened.clone());
        Some(opened)
    }

    fn list_from_disk(&self, arguments: &Value) -> Value {
        match &self.config_dir {
            Some(dir) => tools::list_connections(&read_catalog(dir), &self.prefs, arguments, |_| None),
            None => tools::error(t!("app-no-config-dir")),
        }
    }
}

/// The catalog with the teams, as the window shows it, read without
/// writing anything.
fn read_catalog(dir: &std::path::Path) -> Catalog {
    let (_, mut catalog, _) = catalog::Store::<Catalog>::open(dir.join(crate::CATALOG_FILE));
    catalog.teams.retain(|source| !source.is_legacy());
    let teams: Vec<String> = catalog.teams.iter().map(|source| source.id.clone()).collect();
    for id in teams {
        if let Ok((_, part)) = crate::team::open_local(&crate::team::dir(dir, &id)) {
            crate::team::attach(&mut catalog, &id, &part);
        }
    }
    catalog
}

/// "Claude" for Claude Code and Claude Desktop (`claude-code`,
/// `claude-ai`), the title or name another client gives, or none.
fn client_name(info: Option<&Value>) -> Option<String> {
    let info = info?;
    let name = info.get("name").and_then(Value::as_str).unwrap_or_default();
    if name.to_lowercase().starts_with("claude") {
        return Some("Claude".to_owned());
    }
    let title = info.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty());
    title.or(Some(name)).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned)
}

fn failure(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_window() -> Connect {
        Arc::new(|| Box::pin(async { Err(io::ErrorKind::NotFound.into()) }))
    }

    fn request(id: u64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[tokio::test]
    async fn initialize_answers_a_known_version_and_offers_tools() {
        let server = Server::new(None, McpPrefs::default(), no_window());
        let params = json!({ "protocolVersion": "2025-03-26", "clientInfo": { "name": "claude-code" } });
        let answer = server.handle(request(1, "initialize", params)).await.unwrap();
        assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
        assert!(answer["result"]["capabilities"]["tools"].is_object());
        assert_eq!(server.client.lock().unwrap().as_deref(), Some("Claude"));
        let params = json!({ "protocolVersion": "2099-01-01" });
        let answer = server.handle(request(2, "initialize", params)).await.unwrap();
        assert_eq!(answer["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[tokio::test]
    async fn notifications_get_no_answer_and_unknown_methods_an_error() {
        let server = Server::new(None, McpPrefs::default(), no_window());
        let notification = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(server.handle(notification).await, None);
        let answer = server.handle(request(3, "resources/read", Value::Null)).await.unwrap();
        assert_eq!(answer["error"]["code"], METHOD_NOT_FOUND);
        let answer = server.handle(request(4, "tools/call", json!({ "name": "apagar_tudo" }))).await.unwrap();
        assert_eq!(answer["error"]["code"], INVALID_PARAMS);
    }

    #[tokio::test]
    async fn with_the_window_closed_only_the_list_answers() {
        let dir = std::env::temp_dir().join(format!("trinect-mcp-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(crate::CATALOG_FILE),
            "[[connection]]\nid = \"a\"\nname = \"PDV 224501\"\nhost = \"192.0.2.10\"\n",
        )
        .unwrap();
        let server = Server::new(Some(dir.clone()), McpPrefs::default(), no_window());
        let call = |tool: &str| request(5, "tools/call", json!({ "name": tool, "arguments": {} }));
        let answer = server.handle(call(tools::LIST_CONNECTIONS)).await.unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("PDV 224501"), "{text}");
        assert_eq!(answer["result"].get("isError"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn requests_on_stdin_are_answered_on_stdout() {
        let server = Server::new(None, McpPrefs::default(), no_window());
        let input = format!(
            "{}\nnot json\n{}\n",
            request(1, "ping", Value::Null),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
        );
        let (output, mut read) = tokio::io::duplex(64 * 1024);
        server.serve(input.as_bytes(), output).await.unwrap();
        let mut written = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut read, &mut written).await.unwrap();
        let answers: Vec<Value> = written.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(answers.len(), 2, "{written}");
        assert!(answers.iter().any(|answer| answer["id"] == 1 && answer["result"] == json!({})));
        assert!(answers.iter().any(|answer| answer["error"]["code"] == PARSE_ERROR));
    }

    #[test]
    fn the_client_name_reads_well_in_the_notice() {
        assert_eq!(client_name(Some(&json!({ "name": "claude-ai" }))).as_deref(), Some("Claude"));
        assert_eq!(
            client_name(Some(&json!({ "name": "cursor-vscode", "title": "Cursor" }))).as_deref(),
            Some("Cursor")
        );
        assert_eq!(client_name(Some(&json!({ "name": " " }))), None);
        assert_eq!(client_name(None), None);
    }
}
