pub(super) fn remaining_after(
    current: u64,
    issued: u64,
    index: usize,
    count: usize,
    occupied: bool,
    remaining: usize,
) -> Option<usize> {
    if current == issued && index < count && !occupied {
        remaining.checked_sub(1)
    } else {
        None
    }
}

pub(super) fn can_claim(completed: bool, cancelled: bool, remaining: usize) -> bool {
    completed && !cancelled && remaining == 0
}

pub(super) fn poll_argument(remaining: usize, first: Option<u64>) -> Option<u64> {
    if remaining == 0 {
        Some(first.unwrap_or_default())
    } else {
        None
    }
}
