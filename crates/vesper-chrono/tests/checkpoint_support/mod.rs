use vesper_chrono::checkpoint::vesper;
use vesper_chrono::{ActivationCheckpoint, CheckpointError, CheckpointLimits};

pub fn encode(cp: &ActivationCheckpoint) -> Vec<u8> {
    let actual = vesper::encode(cp).unwrap();
    assert_eq!(actual, cp.encode());
    actual
}

pub fn decode(
    bytes: &[u8],
    limits: &CheckpointLimits,
) -> Result<ActivationCheckpoint, CheckpointError> {
    let actual = vesper::decode(bytes, limits);
    assert_eq!(actual, ActivationCheckpoint::decode(bytes, limits));
    actual
}

// Exercise the native restore paths with the checkpoint produced by Vesper.
pub fn round_trip(cp: ActivationCheckpoint) -> ActivationCheckpoint {
    let decoded = decode(&encode(&cp), &CheckpointLimits::default()).unwrap();
    assert_eq!(decoded, cp);
    decoded
}
