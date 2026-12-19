//! The Rust renderer the Vesper one replaced, kept to check it against: the
//! `serde_json` descriptor and the `value`, `fields` and `finish` of
//! `vesper_pulse_run_typed_v2`, as they were before #8316.
use crate::pulse::Completed;
use serde_json::{Value, json};
use std::io::Write;
use vesper_fiber_abi::abi::{self, OutputShape, OutputSlot, SessionOutputs, WORD_BYTES};

pub(crate) fn parse(bytes: &[u8]) -> Result<SessionOutputs, String> {
    serde_json::from_slice::<SessionOutputs>(bytes).map_err(|e| e.to_string())
}

fn fields(slots: &[OutputSlot], bytes: &[u8]) -> Result<Value, String> {
    let mut values = serde_json::Map::new();
    for slot in slots {
        values.insert(slot.name.clone(), value(slot, bytes)?);
    }
    Ok(Value::Object(values))
}

fn value(slot: &OutputSlot, bytes: &[u8]) -> Result<Value, String> {
    let bytes = bytes
        .get(slot.offset as usize..)
        .ok_or("session output out of bounds")?;
    let word = || -> Result<u64, String> {
        let bytes = bytes
            .first_chunk::<WORD_BYTES>()
            .ok_or("truncated session output")?;
        Ok(u64::from_le_bytes(*bytes))
    };
    match &slot.shape {
        OutputShape::Integer { signed, bits } => {
            if !(1..=u64::BITS).contains(bits) {
                return Err("invalid integer width".into());
            }
            let shift = u64::BITS - bits;
            let shifted = word()? << shift;
            Ok(if *signed {
                Value::from((shifted as i64) >> shift)
            } else {
                Value::from(shifted >> shift)
            })
        }
        OutputShape::Bool => Ok(Value::Bool(word()? != 0)),
        OutputShape::Unit => Ok(Value::Null),
        OutputShape::Product(fs) => fields(fs, bytes),
        OutputShape::Enum(vs) => {
            let (name, fs) = vs
                .get(word()? as usize)
                .ok_or("invalid session output tag")?;
            Ok(json!({"variant": name, "fields": fields(fs, bytes)?}))
        }
    }
}

pub(crate) fn finish(
    done: &Completed,
    outputs: Option<&SessionOutputs>,
    out: &mut impl Write,
) -> Result<i32, String> {
    match done.status {
        abi::exit::COMPLETE => {
            if let Some(slot) = outputs.and_then(|o| o.result.as_ref()) {
                let result = value(slot, &done.data)?;
                writeln!(out, "{result}").map_err(|e| e.to_string())?;
                Ok(0)
            } else {
                Ok(done.result as i32)
            }
        }
        abi::exit::FAILED => {
            let index = done.result.checked_sub(1).ok_or("invalid failure index")? as usize;
            let slot = outputs
                .and_then(|o| o.failures.get(index))
                .ok_or("unknown session failure")?;
            let payload = value(slot, &done.data)?;
            Err(format!("Fail[{}] {payload}", slot.name))
        }
        _ => Err("session did not return normally".into()),
    }
}
