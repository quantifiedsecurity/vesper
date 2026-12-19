//! What a session reports when it ends: the output descriptor the compiler
//! emits next to `main`, and the result or failure payload it describes. Both
//! are read and rendered in Vesper (`vesper/src/lib.ves`, #8316). The Rust
//! renderer they replace is the differential reference under `cfg(test)`.
#[cfg(test)]
use crate::pulse::Completed;
use crate::{port::vesper as port, session_api::Session};
use std::io::Write;

#[cfg(test)]
pub(crate) mod port_differential;
#[cfg(test)]
mod reference;

/// A descriptor Vesper accepted.
pub(crate) struct Outputs {
    bytes: Vec<u8>,
    #[cfg(test)]
    failures: u64,
}

impl Outputs {
    /// Check the descriptor bytes. The refusal is Vesper's text for it.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let check = port::descriptor_check(bytes);
        if check.refused {
            let reason = port::reason_message(check.reason);
            return Err(String::from_utf8_lossy(&reason).into_owned());
        }
        Ok(Self {
            bytes: bytes.to_vec(),
            #[cfg(test)]
            failures: check.failures,
        })
    }

    /// Whether the session declares failure types, and so needs the fallible
    /// scheduler. (The Vesper runner reads this from the descriptor itself.)
    #[cfg(test)]
    pub(crate) fn has_failures(&self) -> bool {
        self.failures != 0
    }
}

/// Report a session that stopped. A result with a declared shape is written
/// to `out` as one line of JSON; without one the result word is the exit
/// status. A failure comes back as the message of the error.
#[cfg(test)]
pub(crate) fn finish(
    done: &Completed,
    outputs: Option<&Outputs>,
    out: &mut impl Write,
) -> Result<i32, String> {
    let (descriptor, has_descriptor) = bytes(outputs);
    let finished = port::session_finish(
        descriptor,
        has_descriptor,
        done.status,
        done.result,
        &done.data,
    );
    report(&finished, out)
}

/// Run a session's fiber to its exit in Vesper and report it as `finish`
/// does.
pub(crate) fn run(
    session: &mut Session,
    outputs: Option<&Outputs>,
    out: &mut impl Write,
) -> Result<i32, String> {
    let (descriptor, has_descriptor) = bytes(outputs);
    let finished = port::session_run(session.handle(), descriptor, has_descriptor);
    report(&finished, out)
}

fn bytes(outputs: Option<&Outputs>) -> (&[u8], bool) {
    match outputs {
        Some(outputs) => (outputs.bytes.as_slice(), true),
        None => (&[][..], false),
    }
}

fn report(finished: &port::Finished, out: &mut impl Write) -> Result<i32, String> {
    let view = finished.as_ref();
    let error = view.error();
    if !error.is_empty() {
        return Err(String::from_utf8_lossy(error.as_slice()).into_owned());
    }
    let line = view.line();
    if !line.is_empty() {
        out.write_all(line.as_slice())
            .and_then(|()| out.write_all(b"\n"))
            .map_err(|e| e.to_string())?;
    }
    // The status is a C `int`: Vesper reports it sign-extended.
    Ok(view.exit_code() as i32)
}
