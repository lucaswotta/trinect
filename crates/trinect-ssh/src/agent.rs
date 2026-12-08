//! Connection to the system SSH agent.

use russh::keys::PublicKey;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::{AgentClient, AgentStream};

use crate::Attempt;

pub type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// The agent named by `SSH_AUTH_SOCK`.
#[cfg(unix)]
pub async fn connect() -> Result<Agent, Attempt> {
    let socket = std::env::var_os("SSH_AUTH_SOCK").filter(|socket| !socket.is_empty());
    let socket = socket.ok_or(Attempt::AgentNotSet)?;
    AgentClient::connect_uds(&socket)
        .await
        .map(AgentClient::dynamic)
        .map_err(|error| Attempt::AgentUnavailable(error.to_string()))
}

/// `SSH_AUTH_SOCK` when set (a named pipe), then the Windows OpenSSH agent,
/// then Pageant.
#[cfg(windows)]
pub async fn connect() -> Result<Agent, Attempt> {
    const OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";
    let pipe = std::env::var_os("SSH_AUTH_SOCK").unwrap_or_else(|| OPENSSH_PIPE.into());
    let openssh = match AgentClient::connect_named_pipe(&pipe).await {
        Ok(agent) => return Ok(agent.dynamic()),
        Err(error) => error,
    };
    match AgentClient::connect_pageant().await {
        Ok(agent) => Ok(agent.dynamic()),
        Err(pageant) => {
            Err(Attempt::AgentUnavailable(format!("OpenSSH agent: {openssh}; Pageant: {pageant}")))
        }
    }
}

/// The agent and its plain keys; certificates are left out.
pub async fn identities() -> Result<(Agent, Vec<PublicKey>), Attempt> {
    let mut agent = connect().await?;
    let identities =
        agent.request_identities().await.map_err(|error| Attempt::AgentUnavailable(error.to_string()))?;
    let keys = identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            _ => None,
        })
        .collect();
    Ok((agent, keys))
}
