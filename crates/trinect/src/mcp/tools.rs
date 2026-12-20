//! The tools the MCP client sees, and the answers both ends build.
//!
//! Every answer is built here from named fields, never by serializing a
//! catalog type: a field added to the catalog later, a key file among
//! them, does not reach the AI without being listed here.

use serde_json::{Value, json};

use crate::catalog::{Catalog, Connection};
use crate::i18n::t;
use crate::prefs::McpPrefs;

pub const LIST_CONNECTIONS: &str = "listar_conexoes";

/// `tools/list`: name, description and input schema of each tool, in the
/// language of the preferences.
pub fn definitions() -> Vec<Value> {
    vec![json!({
        "name": LIST_CONNECTIONS,
        "description": t!("mcp-tool-list-connections"),
        "inputSchema": {
            "type": "object",
            "properties": {
                "filtro": { "type": "string", "description": t!("mcp-arg-filter") },
            },
        },
        "annotations": { "readOnlyHint": true },
    })]
}

pub fn known(tool: &str) -> bool {
    tool == LIST_CONNECTIONS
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
