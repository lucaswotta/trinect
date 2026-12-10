//! State of the machines: a TCP test on the port of each service, only
//! when the user asks. A test only opens and closes a connection; nothing
//! is sent. Asked to, a round also takes one picture of each VNC screen
//! that answered, for the catalog grid.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};

use crate::catalog::Connection;
use crate::prefs::Preferences;
use crate::snapshot::Snapshot;
use crate::target::{Jump, Secrets, Target};

/// Tests running at the same time, as `prefs.checkMax` of the mockup.
pub const MAX_PARALLEL: usize = 8;
/// A port that does not answer within this is down.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Time a screen has to send its first picture once the session is open.
const PICTURE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckState {
    Up,
    /// The SSH port answers and another port does not.
    SshOnly,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub state: CheckState,
    /// Unix seconds.
    pub at: u64,
    /// Each port tested and whether it answered.
    pub ports: Vec<(u16, bool)>,
}

/// What one test of a connection reaches.
#[derive(Debug, Clone)]
pub struct Probe {
    pub id: String,
    pub host: String,
    pub ssh_port: Option<u16>,
    pub other_port: Option<u16>,
    /// Tested through this jump, logging in with its saved secrets; an
    /// unknown jump host key counts as not answering, since nobody is asked,
    /// unless "Chave de host nova" accepts it.
    pub jump: Option<(Jump, Preferences)>,
    /// The VNC screen to take a picture of once the ports answer.
    pub screen: Option<Screen>,
}

/// What opening a VNC session for one picture needs.
#[derive(Debug, Clone)]
pub struct Screen {
    pub connection: Connection,
    pub jump: Option<Jump>,
    pub prefs: Preferences,
}

impl Probe {
    /// The SSH port when the connection uses SSH (the VNC tunnel goes
    /// through it), and the VNC port when VNC is reached directly.
    pub fn of(connection: &Connection, catalog: &[Connection], prefs: &Preferences) -> Self {
        let services = connection.services;
        let tunnel = services.vnc && connection.vnc.tunnel;
        Self {
            id: connection.id.clone(),
            host: connection.host.clone(),
            ssh_port: (services.ssh || services.sftp || tunnel).then_some(connection.ssh.port),
            other_port: (services.vnc && !connection.vnc.tunnel).then_some(connection.vnc.port),
            jump: Jump::resolve(&connection.ssh.jump, catalog).map(|jump| (jump, prefs.clone())),
            screen: None,
        }
    }

    /// Also takes a picture of the screen, for a connection with VNC.
    pub fn with_screen(
        mut self,
        connection: &Connection,
        catalog: &[Connection],
        prefs: &Preferences,
    ) -> Self {
        if connection.services.vnc {
            let jump = Jump::resolve(&connection.ssh.jump, catalog);
            self.screen = Some(Screen { connection: connection.clone(), jump, prefs: prefs.clone() });
        }
        self
    }

    pub fn ports(&self) -> Vec<u16> {
        self.ssh_port.into_iter().chain(self.other_port).collect()
    }
}

/// Every port answering is up; SSH answering without the other is SSH
/// only; anything else is down.
pub fn state_of(ssh: Option<bool>, other: Option<bool>) -> CheckState {
    match (ssh, other) {
        (None, None) => CheckState::Down,
        (Some(true), None | Some(true)) | (None, Some(true)) => CheckState::Up,
        (Some(true), Some(false)) => CheckState::SshOnly,
        _ => CheckState::Down,
    }
}

/// Opens and closes one TCP connection, from here or from the jump.
pub async fn tcp_probe(probe: Probe, port: u16) -> bool {
    let Some((jump, prefs)) = probe.jump else {
        return matches!(
            tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((probe.host.as_str(), port))).await,
            Ok(Ok(_))
        );
    };
    let Ok(Ok(config)) = tokio::task::spawn_blocking(move || jump.config(&prefs)).await else {
        return false;
    };
    let config = trinect_ssh::Config { connect_timeout: CONNECT_TIMEOUT, ..config };
    let refuse: trinect_ssh::HostKeyPrompt = std::sync::Arc::new(|_| Box::pin(async { false }));
    let Ok(via) = trinect_ssh::Connection::open(&config, refuse).await else {
        return false;
    };
    let opened =
        matches!(tokio::time::timeout(CONNECT_TIMEOUT, via.tunnel(&probe.host, port)).await, Ok(Ok(_)));
    via.close().await;
    opened
}

/// Opens a VNC session only to read one picture of the screen and closes
/// it. Nothing goes to the server: no key, pointer or clipboard. Unknown
/// host keys are refused, since nobody is there to be asked, unless
/// "Chave de host nova" records them; any failure gives `None`, which
/// keeps the picture the grid had.
pub async fn grab_screen(screen: Screen) -> Option<Snapshot> {
    let Screen { connection, jump, prefs } = screen;
    let loaded = tokio::task::spawn_blocking(move || {
        let (secrets, _) = Secrets::load(&connection.id, &connection.inherited_vaults);
        Target::from_connection(&connection, &prefs, secrets, jump).map(|target| (target, prefs))
    });
    let (target, prefs) = loaded.await.ok()?.ok()?;
    grab_target(&target, &prefs).await
}

/// `grab_screen` once the secrets are read.
async fn grab_target(target: &Target, prefs: &Preferences) -> Option<Snapshot> {
    let known_hosts = prefs.known_hosts_path();
    let quality = prefs.thumbnail_quality.params();
    let refuse: trinect_ssh::HostKeyPrompt = Arc::new(|_| Box::pin(async { false }));
    let link = match target.ssh.as_ref().filter(|_| target.tunnel) {
        Some(config) => {
            let link = Arc::new(trinect_ssh::Link::new(config.clone(), refuse.clone()));
            link.connection().await.ok()?;
            Some(link)
        }
        None => None,
    };
    let options = crate::VncOptions {
        jpeg_quality: Some(quality.jpeg_quality),
        compress_level: Some(quality.compress_level),
        reconnect: false,
        update_interval: None,
    };
    let trust = crate::VncTrust { known_hosts, prompt: refuse, on_changed: Box::new(|_| {}) };
    let updated = Arc::new(tokio::sync::Notify::new());
    let on_update = Arc::clone(&updated);
    let on_event = move |event| {
        if matches!(event, trinect_rfb::Event::FramebufferUpdated) {
            on_update.notify_one();
        }
    };
    let session = crate::open_vnc(target, link, options, on_event, trust).await.ok()?;
    tokio::time::timeout(PICTURE_TIMEOUT, updated.notified()).await.ok()?;
    let framebuffer = session.framebuffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (width, height) = (usize::from(framebuffer.width()), usize::from(framebuffer.height()));
    Some(Snapshot::from_framebuffer(framebuffer.rgba(), width, height, crate::snapshot::now()))
}

pub enum Event {
    Started(String),
    Finished(String, CheckResult),
    Screen(String, Snapshot),
}

/// Tests every probe, at most `max` at a time, the ports of one probe
/// one after the other, then takes the picture of a screen that answered
/// within the same limit. Returns when all are done or `events` is gone.
pub async fn run_round<P, F, G, H>(
    probes: Vec<Probe>,
    max: usize,
    probe_port: P,
    grab: G,
    events: Sender<Event>,
) where
    P: Fn(Probe, u16) -> F + Send + Sync + 'static,
    F: Future<Output = bool> + Send,
    G: Fn(Screen) -> H + Send + Sync + 'static,
    H: Future<Output = Option<Snapshot>> + Send,
{
    let permits = Arc::new(Semaphore::new(max.max(1)));
    let probe_port = Arc::new(probe_port);
    let grab = Arc::new(grab);
    let mut tasks = JoinSet::new();
    for probe in probes {
        let Ok(permit) = Arc::clone(&permits).acquire_owned().await else { break };
        if events.send(Event::Started(probe.id.clone())).is_err() {
            break;
        }
        let (probe_port, grab) = (Arc::clone(&probe_port), Arc::clone(&grab));
        let events = events.clone();
        tasks.spawn(async move {
            let mut answered = Vec::new();
            for port in probe.ports() {
                answered.push((port, probe_port(probe.clone(), port).await));
            }
            let find = |port: Option<u16>| port.map(|p| answered.iter().any(|&(q, ok)| q == p && ok));
            let state = state_of(find(probe.ssh_port), find(probe.other_port));
            if let Some(screen) = probe.screen.filter(|_| state != CheckState::Down)
                && let Some(snapshot) = grab(screen).await
            {
                let _ = events.send(Event::Screen(probe.id.clone(), snapshot));
            }
            drop(permit);
            let result = CheckResult { state, at: unix_now(), ports: answered };
            let _ = events.send(Event::Finished(probe.id, result));
        });
    }
    while tasks.join_next().await.is_some() {}
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What a round covers, for the progress line and the notices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    All,
    /// The group and its subgroups, as "Abrir todas" of the same menu.
    Group(String),
    /// One connection, by id, with its name for the notices.
    One {
        id: String,
        name: String,
    },
}

impl Scope {
    pub fn covers(&self, connection: &Connection) -> bool {
        match self {
            Scope::All => true,
            Scope::Group(folder) => connection.in_folder(folder),
            Scope::One { id, .. } => connection.id == *id,
        }
    }
}

/// One round in progress.
pub struct Round {
    pub scope: Scope,
    pub total: usize,
    pub done: usize,
    events: Receiver<Event>,
    task: JoinHandle<()>,
}

/// The last result of each connection and the round in progress.
#[derive(Default)]
pub struct Checker {
    pub results: HashMap<String, CheckResult>,
    /// Connections being tested now.
    pub running: HashSet<String>,
    pub round: Option<Round>,
    /// Pictures the round took, for the app to keep in the gallery.
    screens: Vec<(String, Snapshot)>,
}

impl Checker {
    /// The pictures taken since the last call.
    pub fn take_screens(&mut self) -> Vec<(String, Snapshot)> {
        std::mem::take(&mut self.screens)
    }

    pub fn is_running(&self) -> bool {
        self.round.is_some()
    }

    /// Starts a round unless one is running; false when it did not start.
    pub fn start(
        &mut self,
        runtime: &Handle,
        connections: &[&Connection],
        catalog: &[Connection],
        prefs: &Preferences,
        scope: Scope,
        screens: bool,
    ) -> bool {
        if self.round.is_some() || connections.is_empty() {
            return false;
        }
        let probes: Vec<Probe> = connections
            .iter()
            .map(|c| {
                let probe = Probe::of(c, catalog, prefs);
                if screens { probe.with_screen(c, catalog, prefs) } else { probe }
            })
            .collect();
        let (sender, events) = mpsc::channel();
        let total = probes.len();
        let task = runtime.spawn(run_round(probes, MAX_PARALLEL, tcp_probe, grab_screen, sender));
        self.round = Some(Round { scope, total, done: 0, events, task });
        true
    }

    /// Stops the round; returns how many were done of how many.
    pub fn cancel(&mut self) -> Option<(usize, usize)> {
        let round = self.round.take()?;
        round.task.abort();
        self.running.clear();
        Some((round.done, round.total))
    }

    /// Takes the results that arrived; returns the round that just ended.
    pub fn poll(&mut self) -> Option<Round> {
        let round = self.round.as_mut()?;
        while let Ok(event) = round.events.try_recv() {
            match event {
                Event::Started(id) => {
                    self.running.insert(id);
                }
                Event::Finished(id, result) => {
                    self.running.remove(&id);
                    self.results.insert(id, result);
                    round.done += 1;
                }
                Event::Screen(id, snapshot) => self.screens.push((id, snapshot)),
            }
        }
        if round.done >= round.total || round.task.is_finished() && round.events.try_recv().is_err() {
            self.running.clear();
            return self.round.take();
        }
        None
    }

    /// What the catalog draws this frame.
    pub fn view(&self) -> CheckView {
        CheckView {
            states: self.results.iter().map(|(id, result)| (id.clone(), result.state)).collect(),
            running: self.running.clone(),
            progress: self.round.as_ref().map(|round| (round.done, round.total)),
            last_at: self.results.values().map(|result| result.at).max(),
        }
    }
}

/// A copy of the checker for one frame of the catalog.
#[derive(Debug, Clone, Default)]
pub struct CheckView {
    /// The last result of each connection, for the filter and the order.
    pub states: HashMap<String, CheckState>,
    pub running: HashSet<String>,
    /// Done and total of the round in progress.
    pub progress: Option<(usize, usize)>,
    /// Unix seconds of the newest result.
    pub last_at: Option<u64>,
}

impl CheckView {
    pub fn state(&self, id: &str) -> Option<CheckState> {
        self.states.get(id).copied()
    }

    /// Counts of "2 ligadas, 1 fora do ar" of the group header, in the
    /// mockup order; states without a connection are left out.
    pub fn summary<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Vec<(CheckState, usize)> {
        let mut counts = [(CheckState::Up, 0), (CheckState::SshOnly, 0), (CheckState::Down, 0)];
        for state in ids.filter_map(|id| self.state(id)) {
            if let Some(slot) = counts.iter_mut().find(|(s, _)| *s == state) {
                slot.1 += 1;
            }
        }
        counts.into_iter().filter(|(_, count)| *count > 0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    fn probe(id: &str, port: u16) -> Probe {
        Probe {
            id: id.into(),
            host: "127.0.0.1".into(),
            ssh_port: Some(port),
            other_port: None,
            jump: None,
            screen: None,
        }
    }

    #[test]
    fn states_from_the_ports() {
        assert_eq!(state_of(Some(true), Some(true)), CheckState::Up);
        assert_eq!(state_of(Some(true), None), CheckState::Up);
        assert_eq!(state_of(None, Some(true)), CheckState::Up);
        assert_eq!(state_of(Some(true), Some(false)), CheckState::SshOnly);
        assert_eq!(state_of(Some(false), Some(true)), CheckState::Down);
        assert_eq!(state_of(Some(false), None), CheckState::Down);
    }

    fn named(name: &str, host: &str) -> Connection {
        let mut connection = Connection::new();
        connection.name = name.into();
        connection.host = host.into();
        connection
    }

    #[test]
    fn ports_follow_the_services() {
        let mut connection = named("a", "192.0.2.1");
        connection.services = crate::catalog::Services { sftp: false, vnc: true, ssh: false };
        connection.vnc.tunnel = true;
        assert_eq!(Probe::of(&connection, &[], &Preferences::default()).ports(), vec![22]);
        connection.vnc.tunnel = false;
        assert_eq!(Probe::of(&connection, &[], &Preferences::default()).ports(), vec![5900]);
        connection.services.ssh = true;
        connection.ssh.port = 2222;
        assert_eq!(Probe::of(&connection, &[], &Preferences::default()).ports(), vec![2222, 5900]);
    }

    #[test]
    fn group_scope_covers_the_subgroups() {
        let in_folder = |folder: &str| Connection { folder: folder.into(), ..Connection::new() };
        let scope = Scope::Group("Filiais".into());
        assert!(scope.covers(&in_folder("Filiais")));
        assert!(scope.covers(&in_folder("Filiais/Filial 117")));
        assert!(!scope.covers(&in_folder("Filiais 2")));
        assert!(!scope.covers(&in_folder("")));
        assert!(Scope::All.covers(&in_folder("")));
        let one = in_folder("Filiais");
        let scope = Scope::One { id: one.id.clone(), name: "Estação 301".into() };
        assert!(scope.covers(&one));
        assert!(!scope.covers(&in_folder("Filiais")));
    }

    #[test]
    fn preferences_with_the_old_periodic_check_still_load() {
        let old: Preferences = toml::from_str("auto_reconnect = false\nperiodic_check = true\n").unwrap();
        assert_eq!(old, Preferences { auto_reconnect: false, ..Preferences::default() });
    }

    async fn no_screen(_: Screen) -> Option<Snapshot> {
        None
    }

    /// Screens that answer get their picture; one that is down is not
    /// opened, and a grab that fails sends nothing, so the old picture stays.
    #[tokio::test]
    async fn round_takes_pictures_of_the_screens_that_answer() {
        let screen = |id: &str| {
            let mut connection = named(id, "127.0.0.1");
            connection.id = id.into();
            connection.services = crate::catalog::Services { sftp: false, vnc: true, ssh: false };
            Screen { connection, jump: None, prefs: Preferences::default() }
        };
        let probes: Vec<Probe> = ["up", "down", "broken", "plain"]
            .into_iter()
            .map(|id| Probe { screen: (id != "plain").then(|| screen(id)), ..probe(id, 22) })
            .collect();
        let answers = |probe: Probe, _: u16| async move { probe.id != "down" };
        let grabbed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let asked = Arc::clone(&grabbed);
        let grab = move |screen: Screen| {
            asked.lock().unwrap().push(screen.connection.id.clone());
            async move {
                (screen.connection.id == "up").then(|| Snapshot {
                    width: 1,
                    height: 1,
                    rgba: vec![0; 4],
                    taken: 7,
                })
            }
        };
        let (sender, events) = mpsc::channel();
        run_round(probes, MAX_PARALLEL, answers, grab, sender).await;
        let pictures: Vec<String> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Screen(id, snapshot) => Some(format!("{id}@{}", snapshot.taken)),
                _ => None,
            })
            .collect();
        assert_eq!(pictures, ["up@7"]);
        let mut asked = grabbed.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, ["broken", "up"]);
    }

    /// A VNC server of 8x8 that sends one gray picture, without password,
    /// and returns the types of the messages the client sent.
    async fn fake_vnc_server() -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
        use tokio::io::AsyncWriteExt;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(b"RFB 003.008\n").await.unwrap();
            stream.read_exact(&mut [0u8; 12]).await.unwrap();
            stream.write_all(&[1, 1]).await.unwrap();
            stream.read_u8().await.unwrap();
            stream.write_all(&0u32.to_be_bytes()).await.unwrap();
            stream.read_u8().await.unwrap();
            let mut init = vec![0, 8, 0, 8, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];
            init.extend_from_slice(&0u32.to_be_bytes());
            stream.write_all(&init).await.unwrap();
            let mut kinds = Vec::new();
            let mut answered = false;
            while let Ok(kind) = stream.read_u8().await {
                kinds.push(kind);
                let rest = match kind {
                    0 => 19,
                    2 => {
                        stream.read_u8().await.unwrap();
                        4 * usize::from(stream.read_u16().await.unwrap())
                    }
                    3 => 9,
                    4 => 7,
                    5 => 5,
                    6 => {
                        stream.read_exact(&mut [0u8; 3]).await.unwrap();
                        stream.read_u32().await.unwrap() as usize
                    }
                    _ => break,
                };
                let mut skipped = vec![0u8; rest];
                if stream.read_exact(&mut skipped).await.is_err() {
                    break;
                }
                if kind == 3 && !answered {
                    answered = true;
                    let mut update = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 8, 0, 8, 0, 0, 0, 0];
                    update.extend(std::iter::repeat_n(0x80, 8 * 8 * 4));
                    stream.write_all(&update).await.unwrap();
                }
            }
            kinds
        });
        (port, server)
    }

    /// "Verificar e atualizar a imagem" keeps the first picture and only
    /// reads: no key, pointer or clipboard message reaches the server.
    #[tokio::test]
    async fn grab_reads_one_picture_and_sends_no_input() {
        let (port, server) = fake_vnc_server().await;
        let mut connection = named("tela", "127.0.0.1");
        connection.services = crate::catalog::Services { sftp: false, vnc: true, ssh: false };
        connection.vnc.tunnel = false;
        connection.vnc.port = port;
        let dir = std::env::temp_dir().join(format!("trinect-grab-{}", std::process::id()));
        let prefs = Preferences { known_hosts: Some(dir.join("known_hosts")), ..Preferences::default() };
        let target = Target::from_connection(&connection, &prefs, Secrets::default(), None).unwrap();
        let snapshot = grab_target(&target, &prefs).await.expect("a picture");
        assert_eq!((snapshot.width, snapshot.height), (8, 8));
        assert_eq!(&snapshot.rgba[..3], &[0x80, 0x80, 0x80]);
        let kinds = tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
        assert!(kinds.contains(&3), "{kinds:?}");
        assert!(kinds.iter().all(|kind| ![4, 5, 6].contains(kind)), "{kinds:?}");
    }

    /// The round with pictures logs in to SSH with a prompt that refuses:
    /// with "Perguntar" a machine never reached gives no picture; with
    /// "Aceitar e gravar" its key is recorded and the login goes on. The
    /// test server echoes what a tunnel carries, so the VNC part of the
    /// picture is left to `grab_reads_one_picture_and_sends_no_input`.
    #[tokio::test]
    async fn the_tunnel_of_a_picture_records_a_new_key_with_accept_new() {
        use crate::ports::ssh_server::{ALL_METHODS, PASSWORD, USER, start_server};
        let ssh_port = start_server("host_a", ALL_METHODS).await;
        let mut connection = named("tela", "127.0.0.1");
        connection.services = crate::catalog::Services { sftp: false, vnc: true, ssh: true };
        connection.vnc.tunnel = true;
        connection.ssh.port = ssh_port;
        connection.ssh.user = USER.into();
        let dir = std::env::temp_dir().join(format!("trinect-grab-accept-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let known_hosts = dir.join("known_hosts");
        let secrets = || Secrets { ssh_password: Some(PASSWORD.into()), ..Secrets::default() };

        let ask = Preferences { known_hosts: Some(known_hosts.clone()), ..Preferences::default() };
        let target = Target::from_connection(&connection, &ask, secrets(), None).unwrap();
        assert!(grab_target(&target, &ask).await.is_none());
        assert!(!known_hosts.exists());

        let accept = Preferences { host_keys: crate::prefs::HostKeys::AcceptNew, ..ask };
        let target = Target::from_connection(&connection, &accept, secrets(), None).unwrap();
        let refuse: trinect_ssh::HostKeyPrompt = Arc::new(|_| Box::pin(async { false }));
        let link = trinect_ssh::Link::new(target.ssh.clone().unwrap(), refuse);
        link.connection().await.unwrap();
        let recorded = std::fs::read_to_string(&known_hosts).unwrap();
        assert!(recorded.contains(&format!("[127.0.0.1]:{ssh_port} ")), "{recorded}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A screen that does not answer gives no picture, so the grid keeps
    /// the one it had.
    #[tokio::test]
    async fn grab_of_a_closed_port_gives_nothing() {
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let mut connection = named("tela", "127.0.0.1");
        connection.services = crate::catalog::Services { sftp: false, vnc: true, ssh: false };
        connection.vnc.tunnel = false;
        connection.vnc.port = port;
        let prefs = Preferences::default();
        let target = Target::from_connection(&connection, &prefs, Secrets::default(), None).unwrap();
        assert!(grab_target(&target, &prefs).await.is_none());
    }

    /// A fake server that keeps each connection until the client closes it.
    async fn fake_server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buffer = [0u8; 16];
                    while matches!(stream.read(&mut buffer).await, Ok(n) if n > 0) {}
                });
            }
        });
        port
    }

    // Counts inside the probe, where the permit is held, on paused time:
    // the clock only moves once every task that can start has started, so
    // the peak is exact. A count on the server side lags the client's
    // close and can pass the limit on a busy machine.
    #[tokio::test(start_paused = true)]
    async fn round_never_passes_the_limit() {
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (probe_live, probe_peak) = (Arc::clone(&live), Arc::clone(&peak));
        let slow_probe = move |_: Probe, _: u16| {
            let (live, peak) = (Arc::clone(&probe_live), Arc::clone(&probe_peak));
            async move {
                let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(150)).await;
                live.fetch_sub(1, Ordering::SeqCst);
                true
            }
        };
        let probes: Vec<Probe> = (0..20).map(|n| probe(&format!("c{n}"), 22)).collect();
        let (sender, events) = mpsc::channel();
        run_round(probes, MAX_PARALLEL, slow_probe, no_screen, sender).await;
        let finished: Vec<CheckResult> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Finished(_, result) => Some(result),
                Event::Started(_) | Event::Screen(..) => None,
            })
            .collect();
        assert_eq!(finished.len(), 20);
        assert!(finished.iter().all(|result| result.state == CheckState::Up));
        assert_eq!(peak.load(Ordering::SeqCst), MAX_PARALLEL);
        assert_eq!(live.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn tcp_probe_tells_open_from_closed() {
        let port = fake_server().await;
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(tcp_probe(probe("c", 0), port).await);
        assert!(!tcp_probe(probe("c", 0), closed_port).await);
    }

    #[test]
    fn checker_collects_a_round_against_the_fake_server() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let port = runtime.block_on(fake_server());
        let mut up = named("up", "127.0.0.1");
        up.services = crate::catalog::Services { sftp: false, vnc: false, ssh: true };
        up.ssh.port = port;
        let mut down = up.clone();
        down.id = "down".into();
        down.ssh.port = 1;
        let mut checker = Checker::default();
        assert!(checker.start(
            runtime.handle(),
            &[&up, &down],
            &[],
            &Preferences::default(),
            Scope::All,
            false
        ));
        assert!(!checker.start(runtime.handle(), &[&up], &[], &Preferences::default(), Scope::All, false));
        let deadline = Instant::now() + Duration::from_secs(5);
        let round = loop {
            if let Some(round) = checker.poll() {
                break round;
            }
            assert!(Instant::now() < deadline, "round did not end");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!((round.done, round.total), (2, 2));
        assert_eq!(checker.view().state(&up.id), Some(CheckState::Up));
        assert_eq!(checker.view().state(&down.id), Some(CheckState::Down));
        assert!(checker.running.is_empty());
        let view = checker.view();
        assert_eq!(view.progress, None);
        assert_eq!(
            view.summary([up.id.as_str(), down.id.as_str()].into_iter()),
            vec![(CheckState::Up, 1), (CheckState::Down, 1)]
        );
    }

    /// Needs the containers of `trinect-ssh/tests/jump.rs`: the target is
    /// named by a container name only the jump resolves.
    #[tokio::test]
    #[ignore = "needs the trinect-f3 containers"]
    async fn probe_goes_through_the_jump() {
        let dir = std::env::temp_dir().join(format!("trinect-probe-jump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../trinect-ssh/tests/fixtures/keys/id_ed25519");
        let prefs = Preferences { known_hosts: Some(dir.join("known_hosts")), ..Preferences::default() };
        let mut jump = Connection::new();
        jump.host = "127.0.0.1".into();
        jump.ssh = crate::catalog::SshSettings {
            port: 2223,
            user: "ops".into(),
            key_file: Some(key),
            ..Default::default()
        };
        // The probe never asks about host keys, so the jump's is learned first.
        let config = Jump::resolve(&jump.id, std::slice::from_ref(&jump)).unwrap().config(&prefs).unwrap();
        let accept: trinect_ssh::HostKeyPrompt = Arc::new(|_| Box::pin(async { true }));
        trinect_ssh::Connection::open(&config, accept).await.unwrap();

        let mut target = Connection::new();
        target.host = "trinect-f3-target".into();
        target.services.ssh = true;
        target.ssh.jump = jump.id.clone();
        let catalog = [jump, target.clone()];
        let through = Probe::of(&target, &catalog, &prefs);
        assert!(tcp_probe(through.clone(), 22).await);
        assert!(!tcp_probe(through, 23).await);
        let direct = Probe::of(&target, &[], &prefs);
        assert!(!tcp_probe(direct, 22).await);
    }
}
