//! The frame stack in Vesper (`vesper/src/frames.ves`), behind the same API.
use super::{Address, FrameError, FrameId};
use crate::port::vesper as port;

/// A stack has unique ownership and deliberately has no Clone implementation.
/// IDs are monotonic, including after popping; a stale address cannot acquire a
/// new owner when its physical storage is reused.
pub struct FrameStack {
    inner: port::FrameStack,
}

fn to_port(address: Address) -> port::Address {
    port::Address {
        frame: port::FrameId {
            bits: address.frame.bits(),
        },
        offset: address.offset,
    }
}

fn from_port(address: port::Address) -> Address {
    Address {
        frame: FrameId(address.frame.bits),
        offset: address.offset,
    }
}

fn error(e: port::FrameError) -> FrameError {
    match e {
        port::FrameError::Allocation => FrameError::Allocation,
        port::FrameError::ExhaustedIds => FrameError::ExhaustedIds,
        port::FrameError::InvalidSize => FrameError::InvalidSize,
        port::FrameError::StaleFrame => FrameError::StaleFrame,
        port::FrameError::OutOfBounds => FrameError::OutOfBounds,
        port::FrameError::NotTopFrame => FrameError::NotTopFrame,
    }
}

impl FrameStack {
    pub fn new(segment_size: usize) -> Result<Self, FrameError> {
        port::frame_stack_new(segment_size as u64)
            .map(|inner| Self { inner })
            .map_err(error)
    }
    pub fn depth(&self) -> usize {
        port::frame_stack_depth(&self.inner) as usize
    }
    pub fn segments(&self) -> usize {
        port::frame_stack_segments(&self.inner) as usize
    }
    pub fn bytes(&self) -> usize {
        port::frame_stack_bytes(&self.inner) as usize
    }
    pub fn live_id(&self, bits: u64) -> Result<FrameId, FrameError> {
        port::frame_stack_live_id(&self.inner, bits)
            .map(|id| FrameId(id.bits))
            .map_err(error)
    }
    pub fn write_address(
        &mut self,
        destination: Address,
        value: Address,
    ) -> Result<(), FrameError> {
        port::frame_stack_write_address(&mut self.inner, to_port(destination), to_port(value))
            .map_err(error)
    }
    pub fn read_address(&self, source: Address) -> Result<Address, FrameError> {
        port::frame_stack_read_address(&self.inner, to_port(source))
            .map(from_port)
            .map_err(error)
    }
    pub fn push(&mut self, length: u32) -> Result<FrameId, FrameError> {
        port::frame_stack_push(&mut self.inner, length)
            .map(|id| FrameId(id.bits))
            .map_err(error)
    }
    pub fn read(&self, address: Address, length: usize) -> Result<Vec<u8>, FrameError> {
        port::frame_stack_read(&self.inner, to_port(address), length as u64).map_err(error)
    }
    pub fn write(&mut self, address: Address, bytes: &[u8]) -> Result<(), FrameError> {
        port::frame_stack_write(&mut self.inner, to_port(address), bytes).map_err(error)
    }
    pub fn read_word(&self, address: Address) -> Result<u64, FrameError> {
        port::frame_stack_read_word(&self.inner, to_port(address)).map_err(error)
    }
    pub fn write_word(&mut self, address: Address, value: u64) -> Result<(), FrameError> {
        port::frame_stack_write_word(&mut self.inner, to_port(address), value).map_err(error)
    }
    /// Return the frame's owned representation for its explicit drop/unpack
    /// plan. An out-of-order pop leaves the stack intact.
    pub fn pop(&mut self, id: FrameId) -> Result<Vec<u8>, FrameError> {
        port::frame_stack_pop(&mut self.inner, port::FrameId { bits: id.bits() }).map_err(error)
    }
    /// Move every segment to fresh storage; places and ownership are kept.
    pub fn relocate(&mut self) -> Result<(), FrameError> {
        port::frame_stack_relocate(&mut self.inner);
        Ok(())
    }
}
