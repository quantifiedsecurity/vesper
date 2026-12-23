# @vesper/isolation

Hardware isolation domains (design §13.4), in Vesper: Intel MPK/PKU protection keys on Linux
x86_64 and the Arm Permission Overlay Extension (`POR_EL0`) on Linux AArch64.

- `types`: mechanisms, the reasons a host is unavailable, domain errors and how a child ended.
- `hw`: the rights register, keys, tagged mappings and the clock. The register and its fence are
  leaf functions of the backend, which `sys/isolation.vsys` declares per architecture, so one source builds for
  both architectures.
- `domain`: a protection key plus the page-aligned regions tagged with it. `Domain` is a linear
  value: `domain_close` unmaps the regions and then frees the key. `with_revoked` runs a function
  with the thread's write or all access to the domain revoked and restores the register after.
- `contain`: `contain` and `run_child` run work in a forked child so a hardware fault ends the
  child, not the caller. The child reports little-endian words on descriptor 3; a SIGSEGV or
  SIGBUS handler adds a fault record and leaves with `_exit`. `protected_call` runs a legacy
  function with the domain write-protected and returns its reply frame; `decode_reply` checks
  the frame.

A domain is for one thread: the rights register is per-thread state. The child is a
single-threaded copy of the caller and keeps only stdio and its report pipe.

`tests/executable/isolation` builds the package into an executable that runs the child and
fault scenarios and compares each with `data/isolation.golden`. The handlers are Vesper
functions handed to C, which only compiled code runs, so `vesper test` cannot run them. The
scenarios that need protection keys run only on a host that has them.
