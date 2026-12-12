//! The coordinator relays Chorus frames over one private loopback connection
//! per process. A missing link suppresses delivery. An unexpected disconnect,
//! timeout or malformed frame always fails the run.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub const WORKER: &str = "--replica";
pub(crate) const CUT_EXIT: i32 = 73;
pub(crate) const OVERWRITE_EXIT: i32 = 74;
const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(5);
const MAX_MESSAGE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Startup {
    Fresh,
    ShortWrite,
    Overwrite,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) enum Tail {
    Clean,
    Incomplete,
    InvalidFrame,
}

#[derive(Serialize, Deserialize, Debug)]
pub(crate) enum Request {
    Campaign(u64),
    Vote(Vec<u8>),
    Elect {
        votes: u64,
        now: u64,
    },
    Propose(u64),
    Prepare(u32),
    Append(Vec<u8>),
    Acknowledge {
        peer: u32,
        last: u64,
        now: u64,
        frame: Vec<u8>,
    },
    Apply,
    CutWal(u32),
    BeginRead,
    FinishRead,
    Inspect,
    Shutdown,
}

#[derive(Serialize, Deserialize, Debug)]
pub(crate) struct Snapshot {
    pub term: u64,
    pub voted_for: Option<u32>,
    pub log: Vec<(u64, u64)>,
    pub committed: usize,
    pub values: Vec<u64>,
}

pub(crate) struct Channel(TcpStream);

impl Channel {
    pub fn new(socket: TcpStream) -> Result<Self> {
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        socket.set_nodelay(true)?;
        Ok(Self(socket))
    }

    pub fn send(&mut self, value: impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec(&value)?;
        ensure!(bytes.len() <= MAX_MESSAGE, "oversized swarm message");
        self.0.write_all(&(bytes.len() as u32).to_be_bytes())?;
        self.0.write_all(&bytes)?;
        Ok(())
    }

    pub fn recv<T: DeserializeOwned>(&mut self) -> Result<T> {
        let mut header = [0; size_of::<u32>()];
        self.0.read_exact(&mut header)?;
        let size = u32::from_be_bytes(header) as usize;
        ensure!(size <= MAX_MESSAGE, "oversized swarm message");
        let mut bytes = vec![0; size];
        self.0.read_exact(&mut bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

// Reap children on the normal path and on every early exit, including a
// failure during startup, before removing the temporary directories.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    fn wait_for_exit(&mut self) -> Result<i32> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait()? {
                return status
                    .code()
                    .with_context(|| format!("worker failed: {status}"));
            }
            ensure!(start.elapsed() < TIMEOUT, "worker failed to exit");
            std::thread::sleep(POLL);
        }
    }
}

pub(crate) struct Worker {
    process: Process,
    channel: Channel,
    id: u32,
}

impl Worker {
    pub fn start(exe: &Path, dir: &Path, id: u32, nodes: u32, startup: Startup) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let mut process = Process(
            Command::new(exe)
                .arg(WORKER)
                .arg(listener.local_addr()?.port().to_string())
                .arg(id.to_string())
                .arg(nodes.to_string())
                .arg(dir)
                .spawn()?,
        );
        let start = Instant::now();
        let socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if let Some(status) = process.0.try_wait()? {
                        bail!("node {id} exited during startup with {status}");
                    }
                    ensure!(start.elapsed() < TIMEOUT, "node {id} failed to connect");
                    std::thread::sleep(POLL);
                }
                Err(e) => return Err(e.into()),
            }
        };
        let mut channel = Channel::new(socket)?;
        let (pid, created, tail): (u32, bool, Tail) = channel.recv()?;
        let expected = match startup {
            Startup::Fresh => created && tail == Tail::Clean,
            Startup::ShortWrite => !created && tail == Tail::Incomplete,
            Startup::Overwrite => !created && matches!(tail, Tail::Incomplete | Tail::InvalidFrame),
        };
        ensure!(
            pid == process.0.id() && expected,
            "unexpected {startup:?} startup on node {id}: pid={pid} created={created} tail={tail:?}"
        );
        Ok(Self {
            process,
            channel,
            id,
        })
    }

    pub fn call<T: DeserializeOwned>(&mut self, request: Request) -> Result<T> {
        self.channel.send(&request)?;
        self.channel
            .recv()
            .with_context(|| format!("node {}: {request:?}", self.id))
    }

    pub fn cut(&mut self, bytes: u32) -> Result<Startup> {
        self.channel.send(Request::CutWal(bytes))?;
        match self.process.wait_for_exit()? {
            CUT_EXIT => Ok(Startup::ShortWrite),
            OVERWRITE_EXIT => Ok(Startup::Overwrite),
            code => bail!("unexpected exit {code} during WAL cut on node {}", self.id),
        }
    }

    pub fn shutdown(&mut self) -> Result<()> {
        self.call::<()>(Request::Shutdown)?;
        let code = self.process.wait_for_exit()?;
        ensure!(
            code == 0,
            "shutdown failed on node {}: exit {code}",
            self.id
        );
        Ok(())
    }
}
