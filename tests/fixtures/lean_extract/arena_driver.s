// Linux entry point for the linked dynamic allocator. The four input words
// precede the expected result and its two sentinels. A nonzero exit status
// identifies the first failing row (one-based).
.equ WORD, 8
.equ START, 0
.equ AMOUNT, START + WORD
.equ LIMIT, AMOUNT + WORD
.equ ALIGNMENT, LIMIT + WORD
.equ INPUT_BYTES, ALIGNMENT + WORD
.equ RESULT_WORDS, 4
.equ REPLY_TAG, WORD
.equ REPLY_ADDRESS, REPLY_TAG + WORD
.equ REPLY_NEXT, REPLY_ADDRESS + WORD
.equ GUARDED_BYTES, (RESULT_WORDS + 2) * WORD
.equ ROW_BYTES, INPUT_BYTES + GUARDED_BYTES
.equ SENTINEL, 0x5a5a
.equ NONE, 0
.equ SOME, 1
.equ MAX_U64, -1
.equ HIGH_BIT, 0x8000000000000000

.section .rodata
.balign WORD
.macro request start, amount, limit, alignment, tag, address, next, work
    .quad \start, \amount, \limit, \alignment
    .quad SENTINEL, \tag, \address, \next, \work, SENTINEL
.endm

.Lrows:
    // Zero divisor, zero-sized requests, exact fit and one byte short.
    request 0, 0, 0, 0, NONE, 0, 0, 0
    request 1, 1, MAX_U64, 0, NONE, 0, 0, 0
    request 0, 0, 0, 1, SOME, 0, 0, 0
    request 3, 0, 8, 8, SOME, 8, 8, 5
    request 8, 5, 13, 8, SOME, 8, 13, 5
    request 3, 5, 13, 8, SOME, 8, 13, 10
    request 3, 5, 12, 8, NONE, 0, 0, 0
    request 9, 0, 8, 1, NONE, 0, 0, 0
    // General unsigned remainder, including divisors wider than a signed word.
    request 7, 2, 14, 6, SOME, 12, 14, 7
    request 1, 0, MAX_U64, MAX_U64, SOME, MAX_U64, MAX_U64, -2
    request HIGH_BIT, 1, MAX_U64, HIGH_BIT, SOME, HIGH_BIT, HIGH_BIT+1, 1
    request HIGH_BIT, 0, HIGH_BIT-1, 1, NONE, 0, 0, 0
    request 0, MAX_U64, MAX_U64, 1, SOME, 0, MAX_U64, MAX_U64
    request MAX_U64, 0, MAX_U64, MAX_U64, SOME, MAX_U64, MAX_U64, 0
    // The padded address and the new cursor can wrap independently.
    request MAX_U64, 0, MAX_U64, 2, NONE, 0, 0, 0
    request -2, 2, MAX_U64, 2, NONE, 0, 0, 0
    request -2, 1, MAX_U64, 2, SOME, -2, MAX_U64, 1
    request 1, MAX_U64, MAX_U64, 1, NONE, 0, 0, 0
    // Carry the returned cursor into the next request and use the
    // returned address as its amount. The last padded end exceeds 16.
    request 3, 2, 16, 4, SOME, 4, 6, 3
.Lfollow:
    request 6, 4, 16, 5, SOME, 10, 14, 8
    request 14, 10, 16, 5, NONE, 0, 0, 0
.Lend:

.text
.global _start
.type _start, %function
_start:
.if ARM64
    .equ SYS_EXIT, 93
    sub sp, sp, #GUARDED_BYTES
    adr x19, .Lrows
    adr x20, .Lend
    mov x21, #1
.Lrow:
    ldp x1, x2, [x19, #START]
    adr x5, .Lfollow
    cmp x19, x5
    b.lo .Lready
    ldp x2, x1, [sp, #REPLY_ADDRESS]
.Lready:
    mov x5, #SENTINEL
    mov x6, #0
.Lfill:
    str x5, [sp, x6]
    add x6, x6, #WORD
    cmp x6, #GUARDED_BYTES
    b.ne .Lfill

    add x0, sp, #WORD
    ldp x3, x4, [x19, #LIMIT]
    bl vesper_arena_dispatch_arena
    cbnz x0, .Lexit

    add x19, x19, #INPUT_BYTES
    mov x6, #0
.Lcheck:
    ldr x7, [sp, x6]
    ldr x8, [x19], #WORD
    cmp x7, x8
    b.ne .Lexit
    add x6, x6, #WORD
    cmp x6, #GUARDED_BYTES
    b.ne .Lcheck
    add x21, x21, #1
    cmp x19, x20
    b.ne .Lrow
    mov x21, #0
.Lexit:
    mov x0, x21
    mov x8, #SYS_EXIT
    svc #0
.else
    .equ SYS_EXIT, 60
    subq $GUARDED_BYTES, %rsp
    leaq .Lrows(%rip), %rbx
    leaq .Lend(%rip), %r12
    movq $1, %r13
.Lrow:
    movq START(%rbx), %rsi
    movq AMOUNT(%rbx), %rdx
    leaq .Lfollow(%rip), %rax
    cmpq %rax, %rbx
    jb .Lready
    movq REPLY_NEXT(%rsp), %rsi
    movq REPLY_ADDRESS(%rsp), %rdx
.Lready:
    xorq %rax, %rax
.Lfill:
    movq $SENTINEL, (%rsp,%rax)
    addq $WORD, %rax
    cmpq $GUARDED_BYTES, %rax
    jne .Lfill

    leaq WORD(%rsp), %rdi
    movq LIMIT(%rbx), %rcx
    movq ALIGNMENT(%rbx), %r8
    call vesper_arena_dispatch_arena
    testq %rax, %rax
    jne .Lexit
.Lcheck:
    movq (%rsp,%rax), %rcx
    cmpq INPUT_BYTES(%rbx,%rax), %rcx
    jne .Lexit
    addq $WORD, %rax
    cmpq $GUARDED_BYTES, %rax
    jne .Lcheck
    incq %r13
    addq $ROW_BYTES, %rbx
    cmpq %r12, %rbx
    jne .Lrow
    xorq %r13, %r13
.Lexit:
    movq %r13, %rdi
    movq $SYS_EXIT, %rax
    syscall
.endif
.size _start, .-_start
