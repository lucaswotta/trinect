//! Port forwarding over a [`Connection`], like `ssh -L` and `ssh -R`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use russh::Channel;
use russh::client::{ChannelOpenHandle, Msg};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use crate::{Connection, Error, Link};

/// `-R` listening ports on the server and where each one leads here.
pub(crate) type RemoteMap = Arc<Mutex<HashMap<u32, (String, u16)>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// `-L`: listens on this computer, the destination is seen from the server.
    Local,
    /// `-R`: listens on the server, the destination is seen from this computer.
    Remote,
}

/// A running forward. Dropping it stops new connections; [`Forwarding::stop`]
/// also releases the server port of a `-R`.
pub struct Forwarding {
    direction: Direction,
    listen: u16,
    connection: Connection,
    accept: Option<JoinHandle<()>>,
}

impl Connection {
    /// Starts a forward of `listen` to `host:port`. A `-L` listens on the
    /// loopback only, as `ssh -L` does without a bind address.
    pub async fn forward(
        &self,
        direction: Direction,
        listen: u16,
        host: &str,
        port: u16,
    ) -> Result<Forwarding, Error> {
        let host = host.to_string();
        let accept = match direction {
            Direction::Local => {
                let listener = TcpListener::bind(("127.0.0.1", listen)).await.map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AddrInUse {
                        Error::PortInUse(listen)
                    } else {
                        error.into()
                    }
                })?;
                Some(tokio::spawn(serve_local(listener, self.clone(), host, port)))
            }
            Direction::Remote => {
                let key = u32::from(listen);
                if self.remote_forwards.lock().unwrap().insert(key, (host, port)).is_some() {
                    return Err(Error::PortInUse(listen));
                }
                if let Err(error) = self.handle.tcpip_forward("localhost", key).await {
                    self.remote_forwards.lock().unwrap().remove(&key);
                    return Err(match error {
                        russh::Error::RequestDenied => Error::PortInUse(listen),
                        other => other.into(),
                    });
                }
                None
            }
        };
        Ok(Forwarding { direction, listen, connection: self.clone(), accept })
    }
}

impl Forwarding {
    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn listen(&self) -> u16 {
        self.listen
    }

    /// Whether it no longer carries anything: its connection closed or the
    /// link replaced it. A `-L` then refuses every socket, and the server
    /// dropped the port of a `-R`.
    pub fn is_stale(&self, link: &Link) -> bool {
        self.connection.is_closed() || link.replaced(&self.connection)
    }

    /// Stops it and waits until a `-L` lets its port go, so the forward can
    /// start again on the same port.
    pub async fn stop(mut self) {
        if let Some(accept) = self.accept.take() {
            accept.abort();
            let _ = accept.await;
        }
        if self.direction == Direction::Remote {
            self.forget();
            // A closed connection already released the port.
            let _ = self.connection.handle.cancel_tcpip_forward("localhost", u32::from(self.listen)).await;
        }
    }

    fn forget(&mut self) {
        if let Some(accept) = self.accept.take() {
            accept.abort();
        }
        self.connection.remote_forwards.lock().unwrap().remove(&u32::from(self.listen));
    }
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Each accepted socket gets its own channel. Aborting this task drops the
/// set, which ends the connections it carries.
async fn serve_local(listener: TcpListener, connection: Connection, host: String, port: u16) {
    let mut carried = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((mut socket, _)) = accepted else { continue };
                let connection = connection.clone();
                let host = host.clone();
                carried.spawn(async move {
                    if let Ok(mut channel) = connection.tunnel(&host, port).await {
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut channel).await;
                    }
                });
            }
            Some(_) = carried.join_next() => {}
        }
        if connection.is_closed() {
            return;
        }
    }
}

pub(crate) async fn accept_remote(
    forwards: &RemoteMap,
    channel: Channel<Msg>,
    port: u32,
    reply: ChannelOpenHandle,
) {
    let Some((host, port)) = forwards.lock().unwrap().get(&port).cloned() else {
        // Dropping the reply refuses the channel.
        return;
    };
    reply.accept().await;
    tokio::spawn(async move {
        let mut channel = channel.into_stream();
        if let Ok(mut socket) = TcpStream::connect((host.as_str(), port)).await {
            let _ = tokio::io::copy_bidirectional(&mut socket, &mut channel).await;
        }
    });
}
