//! Link against the object compiled from continuation_fission_batch.ves.
use std::cell::Cell;
use std::task::Poll;
use vesper_fiber_abi::escrow::PulseWorkerShard;

const TICKETS: usize = 2;
const WORDS_PER_CAPTURE: usize = 2;
const UNUSED: u64 = u64::MAX;
const TICKET_ID: u64 = 7;
const SUCCESS: u64 = 42;
const FIRST_RESULT: u64 = 91;

#[repr(C)]
struct Packet {
    count: u64,
    captures: [[u64; WORDS_PER_CAPTURE]; TICKETS],
}

#[repr(C)]
struct Mailbox {
    packet: *mut Packet,
    step: Option<unsafe extern "C" fn(*mut Packet)>,
    storage: Packet,
}

unsafe extern "C" {
    fn vesper_pulse_example(early: u64, late: u64, mailbox: *mut Mailbox) -> u64;
}

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn invoke(payload: &mut [u8], result: u64) -> Poll<()> {
    assert_eq!(result, FIRST_RESULT);
    assert_eq!(CALLS.get(), 0);
    // SAFETY: prepare initialized this aligned, leased mailbox in place.
    let mailbox = unsafe { &mut *payload.as_mut_ptr().cast::<Mailbox>() };
    assert_eq!(mailbox.packet, &raw mut mailbox.storage);
    let step = mailbox.step.take().expect("missing cleanup step");
    // SAFETY: the compiled worker and this callback are linked together.
    // The packet belongs exclusively to this poll and all tickets returned.
    unsafe { step(&raw mut mailbox.storage) };
    CALLS.set(1);
    Poll::Ready(())
}

fn batch(early: bool, late: bool, reverse: bool) {
    CALLS.set(0);
    let bytes = size_of::<Mailbox>();
    let mut worker = PulseWorkerShard::admit_batch(bytes, 1, bytes, TICKETS).unwrap();
    let count = if early {
        1
    } else if late {
        TICKETS
    } else {
        0
    };
    let expected = if count == 0 { SUCCESS } else { 0 };
    // SAFETY: a null mailbox requests synchronous cleanup.
    let inline = unsafe { vesper_pulse_example(early.into(), late.into(), std::ptr::null_mut()) };
    assert_eq!(inline, expected);
    let (lease, token) = worker
        .acquire_batch(invoke, |payload| {
            let ptr = payload.as_mut_ptr().cast::<Mailbox>();
            assert!(ptr.is_aligned() && payload.len() >= bytes);
            let mut expected_captures = [[UNUSED; WORDS_PER_CAPTURE]; TICKETS];
            // SAFETY: the reservation is exclusive and has the checked layout.
            let mailbox = unsafe {
                ptr.write(Mailbox {
                    packet: std::ptr::null_mut(),
                    step: None,
                    storage: Packet {
                        count: 0,
                        captures: expected_captures,
                    },
                });
                let result = vesper_pulse_example(early.into(), late.into(), ptr);
                assert_eq!(result, expected);
                &mut *ptr
            };
            if count == 0 {
                assert!(mailbox.packet.is_null() && mailbox.step.is_none());
            } else {
                assert_eq!(mailbox.packet, &raw mut mailbox.storage);
                assert!(mailbox.step.is_some());
            }
            for (page, capture) in expected_captures[..count].iter_mut().rev().enumerate() {
                *capture = [TICKET_ID, page as u64];
            }
            assert_eq!(mailbox.storage.captures, expected_captures);
            let issued = usize::try_from(mailbox.storage.count).unwrap();
            assert_eq!(issued, count);
            issued
        })
        .unwrap();
    assert_eq!(token.operations(), count);
    assert!(!token.complete_at(count, 0));
    if count == 0 {
        assert!(worker.claim(lease).is_ok());
        assert_eq!(worker.poll_one(), None);
        assert_eq!(CALLS.get(), 0);
        return;
    }
    let Err(outstanding) = worker.claim(lease) else {
        panic!("premature release");
    };
    worker.detach(outstanding);
    for i in 0..count {
        assert_eq!(worker.poll_one(), Some(Poll::Pending));
        assert_eq!(CALLS.get(), 0);
        let index = if reverse { count - i - 1 } else { i };
        assert!(token.complete_at(index, FIRST_RESULT + index as u64));
        assert!(!token.complete_at(index, 0));
    }
    assert_eq!(worker.poll_one(), Some(Poll::Ready(())));
    assert_eq!(worker.poll_one(), None);
    assert_eq!(CALLS.get(), 1);
}

fn main() {
    for early in [false, true] {
        for late in [false, true] {
            for reverse in [false, true] {
                batch(early, late, reverse);
            }
        }
    }
}
