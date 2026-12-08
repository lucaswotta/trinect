//! State of the machines: a TCP test on the port of each service, only
//! when the user asks. A test only opens and closes a connection; nothing
//! is sent.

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
use crate::target::Jump;

/// Tests running at the same time, as `prefs.checkMax` of the mockup.
pub const MAX_PARALLEL: usize = 8;
/// A port that does not answer within this is down.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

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
    /// unknown jump host key counts as not answering, since nobody is asked.
    pub jump: Option<(Jump, Preferences)>,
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
        }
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

pub enum Event {
    Started(String),
    Finished(String, CheckResult),
}

/// Tests every probe, at most `max` at a time, the ports of one probe
/// one after the other. Returns when all are done or `events` is gone.
pub async fn run_round<P, F>(probes: Vec<Probe>, max: usize, probe_port: P, events: Sender<Event>)
where
    P: Fn(Probe, u16) -> F + Send + Sync + 'static,
    F: Future<Output = bool> + Send,
{
    let permits = Arc::new(Semaphore::new(max.max(1)));
    let probe_port = Arc::new(probe_port);
    let mut tasks = JoinSet::new();
    for probe in probes {
        let Ok(permit) = Arc::clone(&permits).acquire_owned().await else { break };
        if events.send(Event::Started(probe.id.clone())).is_err() {
            break;
        }
        let probe_port = Arc::clone(&probe_port);
        let events = events.clone();
        tasks.spawn(async move {
            let mut answered = Vec::new();
            for port in probe.ports() {
                answered.push((port, probe_port(probe.clone(), port).await));
            }
            drop(permit);
            let find = |port: Option<u16>| port.map(|p| answered.iter().any(|&(q, ok)| q == p && ok));
            let state = state_of(find(probe.ssh_port), find(probe.other_port));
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
}

impl Scope {
    pub fn covers(&self, connection: &Connection) -> bool {
        match self {
            Scope::All => true,
            Scope::Group(folder) => connection.in_folder(folder),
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
}

impl Checker {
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
    ) -> bool {
        if self.round.is_some() || connections.is_empty() {
            return false;
        }
        let probes: Vec<Probe> = connections.iter().map(|c| Probe::of(c, catalog, prefs)).collect();
        let (sender, events) = mpsc::channel();
        let total = probes.len();
        let task = runtime.spawn(run_round(probes, MAX_PARALLEL, tcp_probe, sender));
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
        Probe { id: id.into(), host: "127.0.0.1".into(), ssh_port: Some(port), other_port: None, jump: None }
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
    }

    #[test]
    fn preferences_with_the_old_periodic_check_still_load() {
        let old: Preferences = toml::from_str("auto_reconnect = false\nperiodic_check = true\n").unwrap();
        assert_eq!(old, Preferences { auto_reconnect: false, ..Preferences::default() });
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
        run_round(probes, MAX_PARALLEL, slow_probe, sender).await;
        let finished: Vec<CheckResult> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Finished(_, result) => Some(result),
                Event::Started(_) => None,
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
        assert!(checker.start(runtime.handle(), &[&up, &down], &[], &Preferences::default(), Scope::All));
        assert!(!checker.start(runtime.handle(), &[&up], &[], &Preferences::default(), Scope::All));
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
