//! Process-local durable state. A Raft ACK follows Chorus persist. A client
//! success additionally requires application of the committed prefix to
//! Quarry. The rows themselves are the durable applied index.
use crate::transport::{CUT_EXIT, Channel, OVERWRITE_EXIT, Request, Snapshot, Tail};
use anyhow::{Context, Result, bail, ensure};
use std::cell::Cell;
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use vesper_chorus::durable::{DurableLog, FsDisk};
use vesper_chorus::replog;
use vesper_quarry::Value;
use vesper_quarry::device::{Device, DeviceError, FileId, FsDevice};
use vesper_quarry::store::{Isolation, LogTail, Store, StoreLimits, Txn};

const TABLE: &str = "appends";
const CREATE: &str = "CREATE TABLE appends (item U64)";

// Interrupt the actual grouped WAL write. Only the requested prefix reaches
// the file. Sync that prefix to make the experiment reproducible, then exit
// without running destructors or returning success to Store::commit.
struct DeviceWithCut {
    disk: FsDevice,
    cut: Cell<Option<usize>>,
}

impl Device for DeviceWithCut {
    fn len(&mut self, file: FileId) -> Result<u64, DeviceError> {
        self.disk.len(file)
    }
    fn read_at(&mut self, file: FileId, offset: u64, buf: &mut [u8]) -> Result<(), DeviceError> {
        self.disk.read_at(file, offset, buf)
    }
    fn set_len(&mut self, file: FileId, len: u64) -> Result<(), DeviceError> {
        self.disk.set_len(file, len)
    }
    fn sync(&mut self, file: FileId) -> Result<(), DeviceError> {
        self.disk.sync(file)
    }
    fn write_at(&mut self, file: FileId, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        if file == FileId::Wal
            && let Some(keep) = self.cut.take()
        {
            if keep == 0 || keep >= data.len() {
                return Err(DeviceError::Io("cut must fall inside WAL write".into()));
            }
            let reused = self.disk.len(file)? > offset + keep as u64;
            self.disk.write_at(file, offset, &data[..keep])?;
            self.disk.sync(file)?;
            std::process::exit(if reused { OVERWRITE_EXIT } else { CUT_EXIT });
        }
        self.disk.write_at(file, offset, data)
    }
}

type Quarry = Store<DeviceWithCut>;

fn scan(store: &Quarry, txn: &Txn) -> Result<Vec<u64>> {
    store
        .scan(txn, TABLE)?
        .into_iter()
        .map(|(_, row)| match row.as_slice() {
            [Value::U64(value)] => Ok(*value),
            _ => bail!("invalid Quarry row {row:?}"),
        })
        .collect()
}

fn read(store: &Quarry) -> Result<Vec<u64>> {
    let txn = store.begin_with(Isolation::Serializable)?;
    let values = scan(store, &txn)?;
    store.commit(txn)?;
    Ok(values)
}

struct Replica {
    core: replog::Replica,
    raft: DurableLog<FsDisk>,
    store: Quarry,
    applied: usize,
}

impl Replica {
    fn persist(&mut self) -> Result<()> {
        let state = self.core.persistent();
        ensure!(
            state
                .log
                .starts_with(&self.raft.state().log[..self.applied]),
            "attempt to replace an applied entry"
        );
        self.raft.persist(&state)?;
        Ok(())
    }

    fn apply(&mut self) -> Result<usize> {
        let committed = self.core.committed();
        ensure!(
            (self.applied..=self.raft.state().log.len()).contains(&committed),
            "invalid Chorus commit index {committed}"
        );
        for entry in &self.raft.state().log[self.applied..committed] {
            let mut txn = self.store.begin_with(Isolation::Serializable)?;
            self.store
                .insert(&mut txn, TABLE, &[Value::U64(entry.cmd)])?;
            ensure!(self.store.commit(txn)?.durable, "undurable Quarry commit");
            self.applied += 1;
        }
        Ok(self.applied)
    }

    fn run(mut self, mut channel: Channel) -> Result<()> {
        let mut reader = None;
        loop {
            match channel.recv()? {
                Request::Campaign(next) => {
                    let frame = self
                        .core
                        .campaign(next)
                        .context("campaign did not advance term")?;
                    self.persist()?;
                    channel.send(frame)?;
                }
                Request::Vote(frame) => {
                    let vote = self
                        .core
                        .vote(&frame)
                        .map_err(|e| anyhow::anyhow!("RequestVote: {e:?}"))?;
                    self.persist()?;
                    channel.send(vote)?;
                }
                Request::Elect { votes, now } => {
                    channel.send(self.core.elect(votes, now))?;
                }
                Request::Propose(value) => {
                    self.core.propose(value);
                    self.persist()?;
                    channel.send(self.raft.state().log.len())?;
                }
                Request::Prepare(peer) => {
                    channel.send(self.core.prepare(peer).context("invalid peer")?)?;
                }
                Request::Append(frame) => {
                    let reply = self
                        .core
                        .append(&frame)
                        .map_err(|e| anyhow::anyhow!("AppendEntries: {e:?}"))?;
                    self.persist()?;
                    channel.send(reply)?;
                }
                Request::Acknowledge {
                    peer,
                    last,
                    now,
                    frame,
                } => {
                    let leading = self
                        .core
                        .acknowledge(peer, last, now, &frame)
                        .map_err(|e| anyhow::anyhow!("AppendAck: {e:?}"))?;
                    ensure!(leading, "leader stepped down or Chorus invariant failed");
                    channel.send(self.core.committed())?;
                }
                Request::Apply => channel.send(self.apply()?)?,
                Request::CutWal(keep) => {
                    self.store.device().cut.set(Some(keep as usize));
                    self.apply()?;
                    bail!("planned cut missed the WAL write");
                }
                Request::BeginRead => {
                    ensure!(reader.is_none(), "read already active");
                    let txn = self.store.begin_with(Isolation::Serializable)?;
                    channel.send(scan(&self.store, &txn)?)?;
                    reader = Some(txn);
                }
                Request::FinishRead => {
                    let Some(txn) = reader.take() else {
                        bail!("no active read");
                    };
                    let values = scan(&self.store, &txn)?;
                    self.store.commit(txn)?;
                    channel.send(values)?;
                }
                Request::Inspect => {
                    self.store.check()?;
                    let values = read(&self.store)?;
                    let stats = self.store.stats();
                    ensure!(
                        self.store.leaked_txns() == 0
                            && stats.active_txns == 0
                            && stats.locks == 0
                            && stats.pinned == 0
                            && stats.leaked_pins == 0,
                        "outstanding Quarry resources: {stats:?}"
                    );
                    channel.send(Snapshot {
                        term: self.raft.state().term,
                        voted_for: self.raft.state().voted_for,
                        log: self
                            .raft
                            .state()
                            .log
                            .iter()
                            .map(|e| (e.term, e.cmd))
                            .collect(),
                        committed: self.core.committed(),
                        values,
                    })?;
                }
                Request::Shutdown => {
                    self.store.close()?;
                    drop(self.core);
                    ensure!(
                        vesper_chorus::port_live_allocations() == 0,
                        "leaked Chorus replica"
                    );
                    return channel.send(());
                }
            }
        }
    }
}

/// Entry point of the child process started by the swarm coordinator.
pub fn serve(port: u16, id: u32, nodes: u32, directory: &Path) -> Result<()> {
    ensure!(
        id < nodes && crate::swarm::NODE_COUNTS.contains(&nodes),
        "invalid replica"
    );
    let mut channel = Channel::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port))?)?;
    let (raft, _) = DurableLog::open(FsDisk::new(directory.join("chorus"))?)?;
    let device = DeviceWithCut {
        disk: FsDevice::open(&directory.join("quarry"))?,
        cut: Cell::new(None),
    };
    let (mut store, report) = Store::open(device, StoreLimits::default())?;
    if report.created {
        store.execute_ddl(CREATE)?;
    }
    // Recovery resets the WAL generation without truncating the old
    // region. A short overwrite can splice the prefix to stale bytes.
    // Only a cut that actually left such bytes may produce an invalid frame.
    let tail = match report.tail {
        Some(LogTail::TornHeader | LogTail::TornPayload) => Tail::Incomplete,
        Some(LogTail::Oversize | LogTail::BadChecksum | LogTail::OutOfSequence) => {
            Tail::InvalidFrame
        }
        None if report.incomplete != 0 => Tail::Incomplete,
        None | Some(LogTail::RegionEnd) => Tail::Clean,
    };
    let values = read(&store)?;
    let state = raft.state();
    ensure!(
        values
            .iter()
            .copied()
            .eq(state.log.iter().take(values.len()).map(|e| e.cmd)),
        "recovered Quarry state is not a prefix of Chorus"
    );
    let core = replog::Replica::recover(nodes, id, values.len(), state)
        .map_err(|e| anyhow::anyhow!("Chorus recovery: {e:?}"))?;
    channel.send((std::process::id(), report.created, tail))?;
    Replica {
        core,
        raft,
        store,
        applied: values.len(),
    }
    .run(channel)
}
