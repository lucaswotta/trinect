//! The tools the MCP client sees, and the answers both ends build.
//!
//! Every answer is built here from named fields, never by serializing a
//! catalog type: a field added to the catalog later, a key file among
//! them, does not reach the AI without being listed here.

use serde_json::{Value, json};

use super::screen;
use crate::catalog::{Catalog, Connection};
use crate::i18n::t;
use crate::prefs::McpPrefs;

pub const LIST_CONNECTIONS: &str = "listar_conexoes";
pub const OPEN_CONNECTION: &str = "abrir_conexao";
pub const CURRENT_SESSION: &str = "sessao_atual";
pub const LIST_SESSIONS: &str = "listar_sessoes";
pub const CLOSE_SESSION: &str = "fechar_sessao";
pub const MACHINE_SUMMARY: &str = "resumo_maquina";
pub const RUN_COMMAND: &str = "executar_comando";
pub const RUN_SAVED: &str = "executar_comando_salvo";
pub const TERMINAL_READ: &str = "terminal_ler";
pub const TERMINAL_TYPE: &str = "terminal_digitar";
pub const WAIT: &str = "aguardar";
pub const LIST_FILES: &str = "listar_arquivos";
pub const READ_FILE: &str = "ler_arquivo";
pub const DOWNLOAD_FILE: &str = "baixar_arquivo";
pub const UPLOAD_FILE: &str = "enviar_arquivo";
pub const DELETE_FILE: &str = "apagar_arquivo";
pub const RENAME_FILE: &str = "renomear_arquivo";
pub const RELEASE_SCREEN: &str = "liberar_tela";
pub const START_TASK: &str = "iniciar_tarefa";
pub const END_TASK: &str = "concluir_tarefa";

/// The output a command gives back: its end, past a notice of the cut.
pub const OUTPUT_LIMIT: usize = 64 * 1024;
pub const DEFAULT_TIMEOUT: u64 = 60;
pub const MAX_TIMEOUT: u64 = 600;
/// Lines `terminal_ler` and `aguardar` look at, history included.
pub const MAX_LINES: usize = 2000;

/// What a command that reads only never holds: a second command, a pipe,
/// a redirection or a substitution.
const CHAINS: [&str; 9] = [";", "|", "&", ">", "<", "`", "$(", "\n", "\r"];

/// Options that make a reading command of the default list write:
/// `journalctl` deletes, rotates or moves the journal with them.
const WRITING_OPTIONS: [&str; 8] = [
    "--vacuum",
    "--rotate",
    "--flush",
    "--sync",
    "--relinquish-var",
    "--smart-relinquish-var",
    "--setup-keys",
    "--update-catalog",
];

/// `tools/list`: name, description and input schema of each tool, in the
/// language of the preferences.
pub fn definitions() -> Vec<Value> {
    let session = || json!({ "type": "integer", "description": t!("mcp-arg-session") });
    let path = |description: String| json!({ "type": "string", "description": description });
    let pixel = || json!({ "type": "integer", "description": t!("mcp-arg-pixel") });
    let timeout = || {
        let description = t!("mcp-arg-timeout", default = DEFAULT_TIMEOUT, max = MAX_TIMEOUT);
        json!({ "type": "integer", "description": description })
    };
    vec![
        tool(
            LIST_CONNECTIONS,
            t!("mcp-tool-list-connections"),
            json!({ "filtro": { "type": "string", "description": t!("mcp-arg-filter") } }),
            &[],
            true,
        ),
        tool(
            OPEN_CONNECTION,
            t!("mcp-tool-open-connection"),
            json!({
                "conexao": { "type": "string", "description": t!("mcp-arg-connection") },
                "endereco": { "type": "string", "description": t!("mcp-arg-address") },
            }),
            &[],
            false,
        ),
        tool(CURRENT_SESSION, t!("mcp-tool-current-session"), json!({}), &[], true),
        tool(LIST_SESSIONS, t!("mcp-tool-list-sessions"), json!({}), &[], true),
        tool(CLOSE_SESSION, t!("mcp-tool-close-session"), json!({ "sessao": session() }), &["sessao"], false),
        tool(MACHINE_SUMMARY, t!("mcp-tool-machine-summary"), json!({ "sessao": session() }), &[], true),
        tool(
            RUN_COMMAND,
            t!("mcp-tool-run-command"),
            json!({
                "sessao": session(),
                "comando": { "type": "string", "description": t!("mcp-arg-command") },
                "prazo_segundos": timeout(),
            }),
            &["comando"],
            false,
        ),
        tool(
            RUN_SAVED,
            t!("mcp-tool-run-saved"),
            json!({
                "sessao": session(),
                "nome": { "type": "string", "description": t!("mcp-arg-saved") },
                "prazo_segundos": timeout(),
            }),
            &["nome"],
            false,
        ),
        tool(
            TERMINAL_READ,
            t!("mcp-tool-terminal-read"),
            json!({
                "sessao": session(),
                "linhas": { "type": "integer", "description": t!("mcp-arg-lines") },
            }),
            &[],
            true,
        ),
        tool(
            TERMINAL_TYPE,
            t!("mcp-tool-terminal-type"),
            json!({
                "sessao": session(),
                "texto": { "type": "string", "description": t!("mcp-arg-type-text") },
                "enter": { "type": "boolean", "description": t!("mcp-arg-enter") },
            }),
            &["texto"],
            false,
        ),
        tool(
            WAIT,
            t!("mcp-tool-wait"),
            json!({
                "sessao": session(),
                "texto": { "type": "string", "description": t!("mcp-arg-wait-text") },
                "prazo_segundos": timeout(),
            }),
            &["texto"],
            true,
        ),
        tool(
            LIST_FILES,
            t!("mcp-tool-list-files"),
            json!({ "sessao": session(), "caminho": path(t!("mcp-arg-folder")) }),
            &[],
            true,
        ),
        tool(
            READ_FILE,
            t!("mcp-tool-read-file"),
            json!({
                "sessao": session(),
                "caminho": path(t!("mcp-arg-file")),
                "limite_bytes": { "type": "integer", "description": t!("mcp-arg-read-limit") },
            }),
            &["caminho"],
            true,
        ),
        tool(
            DOWNLOAD_FILE,
            t!("mcp-tool-download-file"),
            json!({
                "sessao": session(),
                "caminho": path(t!("mcp-arg-file")),
                "destino": path(t!("mcp-arg-local-target")),
            }),
            &["caminho"],
            false,
        ),
        tool(
            UPLOAD_FILE,
            t!("mcp-tool-upload-file"),
            json!({
                "sessao": session(),
                "origem": path(t!("mcp-arg-local-source")),
                "destino": path(t!("mcp-arg-remote-target")),
            }),
            &["origem", "destino"],
            false,
        ),
        tool(
            DELETE_FILE,
            t!("mcp-tool-delete-file"),
            json!({ "sessao": session(), "caminho": path(t!("mcp-arg-file")) }),
            &["caminho"],
            false,
        ),
        tool(
            RENAME_FILE,
            t!("mcp-tool-rename-file"),
            json!({
                "sessao": session(),
                "de": path(t!("mcp-arg-file")),
                "para": path(t!("mcp-arg-new-path")),
            }),
            &["de", "para"],
            false,
        ),
        tool(RELEASE_SCREEN, t!("mcp-tool-release-screen"), json!({ "sessao": session() }), &[], false),
        tool(
            screen::CAPTURE,
            t!("mcp-tool-capture", width = screen::DEFAULT_WIDTH),
            json!({
                "sessao": session(),
                "largura_max": { "type": "integer", "description": t!("mcp-arg-max-width") },
            }),
            &[],
            true,
        ),
        tool(
            screen::CLICK,
            t!("mcp-tool-click"),
            json!({
                "sessao": session(),
                "x": pixel(),
                "y": pixel(),
                "botao": { "type": "string", "enum": ["esquerdo", "direito", "meio"] },
                "duplo": { "type": "boolean", "description": t!("mcp-arg-double") },
            }),
            &["x", "y"],
            false,
        ),
        tool(
            screen::DRAG,
            t!("mcp-tool-drag"),
            json!({ "sessao": session(), "x": pixel(), "y": pixel(), "ate_x": pixel(), "ate_y": pixel() }),
            &["x", "y", "ate_x", "ate_y"],
            false,
        ),
        tool(
            screen::SCROLL,
            t!("mcp-tool-scroll"),
            json!({
                "sessao": session(),
                "x": pixel(),
                "y": pixel(),
                "direcao": { "type": "string", "enum": ["cima", "baixo"] },
                "vezes": { "type": "integer", "description": t!("mcp-arg-times") },
            }),
            &["x", "y"],
            false,
        ),
        tool(
            screen::TYPE,
            t!("mcp-tool-screen-type"),
            json!({ "sessao": session(), "texto": { "type": "string", "description": t!("mcp-arg-screen-text") } }),
            &["texto"],
            false,
        ),
        tool(
            screen::KEY,
            t!("mcp-tool-key"),
            json!({ "sessao": session(), "tecla": { "type": "string", "description": t!("mcp-arg-key") } }),
            &["tecla"],
            false,
        ),
        tool(
            START_TASK,
            t!("mcp-tool-start-task"),
            json!({
                "sessao": session(),
                "descricao": { "type": "string", "description": t!("mcp-arg-task") },
                "usa": {
                    "type": "array",
                    "items": { "type": "string", "enum": ["tela", "comandos", "arquivos"] },
                    "description": t!("mcp-arg-uses"),
                },
            }),
            &["descricao", "usa"],
            false,
        ),
        tool(
            END_TASK,
            t!("mcp-tool-end-task"),
            json!({ "sessao": session(), "resumo": { "type": "string", "description": t!("mcp-arg-summary") } }),
            &[],
            false,
        ),
    ]
}

fn tool(name: &str, description: String, properties: Value, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        "annotations": { "readOnlyHint": read_only },
    })
}

pub fn known(tool: &str) -> bool {
    definitions().iter().any(|definition| definition["name"] == tool)
}

/// A `CallToolResult` with one text block.
pub fn text(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }] })
}

/// A `CallToolResult` the client reads as a failure of the tool, which the
/// AI can act on, unlike a JSON-RPC error.
pub fn error(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }], "isError": true })
}

/// Data as indented JSON text, which every client shows to the model.
pub fn data(value: &Value) -> Value {
    text(serde_json::to_string_pretty(value).expect("plain JSON"))
}

/// The answer to a call the window dropped by closing.
pub fn closed() -> Value {
    error(t!("mcp-window-closed"))
}

/// The session number given as `sessao`, as a number or as digits.
pub fn session_arg(arguments: &Value) -> Option<u64> {
    let value = arguments.get("sessao")?;
    value.as_u64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

/// `prazo_segundos`, within 1 s and `MAX_TIMEOUT`.
pub fn timeout_arg(arguments: &Value) -> std::time::Duration {
    let seconds = arguments.get("prazo_segundos").and_then(Value::as_u64).unwrap_or(DEFAULT_TIMEOUT);
    std::time::Duration::from_secs(seconds.clamp(1, MAX_TIMEOUT))
}

/// `executar_comando` runs it without asking: the command starts with an
/// entry of `allowed` as a whole word, chains nothing and has no option
/// that writes.
pub fn reads_only(command: &str, allowed: &[String]) -> bool {
    let command = command.trim();
    if command.is_empty() || CHAINS.iter().any(|chain| command.contains(chain)) {
        return false;
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    if words.iter().any(|word| WRITING_OPTIONS.iter().any(|option| word.starts_with(option))) {
        return false;
    }
    allowed.iter().any(|entry| {
        let entry: Vec<&str> = entry.split_whitespace().collect();
        !entry.is_empty() && words.starts_with(&entry)
    })
}

/// What a command left: exit code, the end of its output and errors, and
/// whether it was cut or ran out of time.
pub fn exec_result(exec: &trinect_ssh::Exec, timed_out: bool) -> Value {
    let dropped = exec.output.len().saturating_sub(OUTPUT_LIMIT);
    let cut = exec.cut + dropped;
    let output = String::from_utf8_lossy(&exec.output[dropped..]);
    let mut result = json!({ "codigo": exec.code, "saida": output, "prazo_esgotado": timed_out });
    if cut > 0 {
        result["aviso"] = json!(t!("mcp-output-cut", bytes = cut));
    }
    data(&result)
}

/// A string argument, `None` when absent or empty.
pub fn string_arg<'a>(arguments: &'a Value, name: &str) -> Option<&'a str> {
    arguments.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty())
}

/// Team groups stay out until the user lets each team in.
pub fn in_scope(catalog: &Catalog, connection: &Connection, prefs: &McpPrefs) -> bool {
    catalog.team_of(&connection.folder).is_none_or(|team| prefs.teams.contains(&team.id))
}

/// `listar_conexoes`: the connections in scope that match `filtro` in
/// name, address, group or tags; `session` tells the state of the tab
/// open for a connection, if any.
pub fn list_connections(
    catalog: &Catalog,
    prefs: &McpPrefs,
    arguments: &Value,
    session: impl Fn(&str) -> Option<&'static str>,
) -> Value {
    let filter = string_arg(arguments, "filtro").map(str::to_lowercase);
    let entries: Vec<Value> = catalog
        .connections
        .iter()
        .filter(|connection| in_scope(catalog, connection, prefs))
        .map(|connection| (connection, catalog.folder_label(&connection.folder)))
        .filter(|(connection, group)| {
            filter.as_deref().is_none_or(|filter| {
                [connection.name.as_str(), connection.host.as_str(), group.as_str()]
                    .into_iter()
                    .chain(connection.tags.iter().map(String::as_str))
                    .any(|field| field.to_lowercase().contains(filter))
            })
        })
        .map(|(connection, group)| connection_entry(connection, group, session(&connection.id)))
        .collect();
    data(&json!({ "conexoes": entries }))
}

/// The connection in scope named by `wanted`: its id, or its name
/// ignoring case when only one has it.
pub fn find_connection<'a>(
    catalog: &'a Catalog,
    prefs: &McpPrefs,
    wanted: &str,
) -> Result<&'a Connection, String> {
    let in_scope = |connection: &&Connection| in_scope(catalog, connection, prefs);
    if let Some(connection) = catalog.get(wanted).filter(in_scope) {
        return Ok(connection);
    }
    let named: Vec<&Connection> = catalog
        .connections
        .iter()
        .filter(in_scope)
        .filter(|connection| connection.name.trim().eq_ignore_ascii_case(wanted.trim()))
        .collect();
    match named.as_slice() {
        [one] => Ok(one),
        [] => Err(t!("mcp-connection-unknown", name = wanted)),
        many => {
            let ids: Vec<&str> = many.iter().map(|connection| connection.id.as_str()).collect();
            Err(t!("mcp-connection-ambiguous", name = wanted, ids = ids.join(", ")))
        }
    }
}

/// The connection in scope at `host`, for an address the AI typed that
/// the catalog already has, with its credentials.
pub fn connection_at<'a>(
    catalog: &'a Catalog,
    prefs: &McpPrefs,
    host: &str,
    user: &str,
) -> Option<&'a Connection> {
    let mut at_host = catalog
        .connections
        .iter()
        .filter(|connection| in_scope(catalog, connection, prefs) && connection.services.ssh)
        .filter(|connection| connection.host.eq_ignore_ascii_case(host));
    let first = at_host.next()?;
    if user.is_empty() || first.ssh.user == user {
        return Some(first);
    }
    at_host.find(|connection| connection.ssh.user == user)
}

/// What the AI learns of a connection: never the login, the key file or
/// anything of the vault.
pub fn connection_entry(connection: &Connection, group: String, session: Option<&str>) -> Value {
    let services = &connection.services;
    let services: Vec<&str> = [("ssh", services.ssh), ("sftp", services.sftp), ("vnc", services.vnc)]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect();
    json!({
        "id": connection.id,
        "nome": connection.name,
        "grupo": group,
        "endereco": connection.host,
        "servicos": services,
        "tags": connection.tags,
        "observacoes": connection.notes,
        "sessao": session,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Services;

    fn connection(id: &str, name: &str, folder: &str) -> Connection {
        let mut connection: Connection = toml::from_str(&format!(
            "id = \"{id}\"\nname = \"{name}\"\nhost = \"192.0.2.10\"\nfolder = \"{folder}\""
        ))
        .unwrap();
        connection.services = Services { sftp: true, vnc: true, ssh: true };
        connection.ssh.user = "suporte".into();
        connection.ssh.key_file = Some("/home/suporte/.ssh/id_pdv".into());
        connection.notes = "reiniciar fora do pico".into();
        connection
    }

    fn listed(result: &Value) -> Value {
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn the_list_names_services_and_notes_without_login_or_key() {
        let mut catalog = Catalog::default();
        catalog.connections.push(connection("a", "PDV 224501", "Loja 224"));
        catalog.normalize();
        let result = list_connections(&catalog, &McpPrefs::default(), &Value::Null, |_| Some("open"));
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("suporte") && !text.contains("id_pdv"), "{text}");
        let entry = &listed(&result)["conexoes"][0];
        assert_eq!(entry["nome"], "PDV 224501");
        assert_eq!(entry["servicos"], json!(["ssh", "sftp", "vnc"]));
        assert_eq!(entry["observacoes"], "reiniciar fora do pico");
        assert_eq!(entry["sessao"], "open");
    }

    #[test]
    fn the_filter_matches_name_address_group_or_tag() {
        let mut catalog = Catalog::default();
        catalog.connections.push(connection("a", "PDV 224501", "Loja 224"));
        catalog
            .connections
            .push(Connection { host: "10.0.0.7".into(), ..connection("b", "Balança", "Loja 230") });
        catalog.normalize();
        let names = |filter: &str| -> Vec<String> {
            let result =
                list_connections(&catalog, &McpPrefs::default(), &json!({ "filtro": filter }), |_| None);
            listed(&result)["conexoes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["nome"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names("pdv"), ["PDV 224501"]);
        assert_eq!(names("10.0.0"), ["Balança"]);
        assert_eq!(names("loja 2"), ["PDV 224501", "Balança"]);
        assert!(names("nada").is_empty());
    }

    #[test]
    fn a_connection_is_found_by_id_or_by_a_name_only_it_has() {
        let mut catalog = Catalog::default();
        catalog.connections.push(connection("a", "PDV 224501", "Loja 224"));
        catalog.connections.push(connection("b", "Concentrador", "Loja 224"));
        catalog.connections.push(connection("c", "Concentrador", "Loja 230"));
        catalog.normalize();
        let prefs = McpPrefs::default();
        assert_eq!(find_connection(&catalog, &prefs, "a").unwrap().id, "a");
        assert_eq!(find_connection(&catalog, &prefs, "pdv 224501").unwrap().id, "a");
        let ambiguous = find_connection(&catalog, &prefs, "Concentrador").unwrap_err();
        assert!(ambiguous.contains("b, c"), "{ambiguous}");
        assert!(find_connection(&catalog, &prefs, "Balança").is_err());
        assert_eq!(
            connection_at(&catalog, &prefs, "192.0.2.10", "suporte").map(|c| c.id.as_str()),
            Some("a")
        );
        assert!(connection_at(&catalog, &prefs, "192.0.2.10", "root").is_none());
        assert!(connection_at(&catalog, &prefs, "192.0.2.99", "").is_none());
    }

    #[test]
    fn the_session_number_comes_as_a_number_or_digits() {
        assert_eq!(session_arg(&json!({ "sessao": 3 })), Some(3));
        assert_eq!(session_arg(&json!({ "sessao": " 4 " })), Some(4));
        assert_eq!(session_arg(&json!({ "sessao": "x" })), None);
        assert_eq!(session_arg(&json!({})), None);
    }

    #[test]
    fn every_tool_has_a_schema_and_a_description() {
        for definition in definitions() {
            assert!(definition["description"].as_str().is_some_and(|text| text.len() > 20), "{definition}");
            assert_eq!(definition["inputSchema"]["type"], "object");
        }
        assert!(known(OPEN_CONNECTION) && !known("apagar_tudo"));
    }

    #[test]
    fn a_reading_command_runs_without_asking_only_alone() {
        let allowed = McpPrefs::default().read_commands;
        for command in ["df -h", "uptime", "tail -n 50 /var/log/syslog", "systemctl status nginx", " ls "] {
            assert!(reads_only(command, &allowed), "{command}");
        }
        for command in [
            "df -h; rm x",
            "cat /etc/passwd | nc host 1",
            "ls && reboot",
            "cat x > y",
            "echo $(id)",
            "ls `id`",
            "systemctl restart nginx",
            "lsblk",
            "ls\nreboot",
            "journalctl --vacuum-time=1s",
            "journalctl --rotate",
            "",
        ] {
            assert!(!reads_only(command, &allowed), "{command}");
        }
        assert!(!reads_only("df", &["".to_owned(), "  ".to_owned()]));
    }

    #[test]
    fn the_output_keeps_its_end_and_says_how_much_was_cut() {
        let mut output = vec![b'a'; OUTPUT_LIMIT];
        output.extend_from_slice(b"fim");
        let exec = trinect_ssh::Exec { code: Some(0), output, cut: 10 };
        let result: Value =
            serde_json::from_str(exec_result(&exec, false)["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(result["saida"].as_str().unwrap().ends_with("fim"));
        assert_eq!(result["saida"].as_str().unwrap().len(), OUTPUT_LIMIT);
        assert!(result["aviso"].as_str().unwrap().contains("13"));
        assert_eq!(result["codigo"], 0);
        assert_eq!(timeout_arg(&json!({ "prazo_segundos": 9999 })).as_secs(), MAX_TIMEOUT);
        assert_eq!(timeout_arg(&json!({})).as_secs(), DEFAULT_TIMEOUT);
    }

    #[test]
    fn team_connections_stay_out_until_the_team_is_let_in() {
        let mut catalog = Catalog::default();
        catalog.teams.push(toml::from_str("id = \"suporte\"\nname = \"Suporte\"\nsrc = \"/x\"").unwrap());
        let part = Catalog { connections: vec![connection("t", "Servidor", "")], ..Catalog::default() };
        crate::team::attach(&mut catalog, "suporte", &part);
        let count = |prefs: &McpPrefs| {
            listed(&list_connections(&catalog, prefs, &Value::Null, |_| None))["conexoes"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(count(&McpPrefs::default()), 0);
        let prefs = McpPrefs { teams: ["suporte".to_owned()].into(), ..McpPrefs::default() };
        assert_eq!(count(&prefs), 1);
    }
}
