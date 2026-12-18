// Linux AArch64 entry point for the five exports checked by StateExports.
// Keep the borrowed word on a 16-byte aligned stack and check both the
// returned old value and the write through X0 after each state operation.
.equ SYS_EXIT, 93
.equ STACK_SLOT, 16
.equ INITIAL, 42
.equ LAST_WORD, -1
.equ SUCCESS, 0
.equ FAILURE, 1

.text
.global _start
.type _start, %function
_start:
    sub sp, sp, #STACK_SLOT
    mov x0, #LAST_WORD
    bl vesper_refinement_inc
    cbnz x0, .Lfailed

    mov x0, #INITIAL
    mov x1, #1
    bl vesper_refinement_saturating_add_u64
    cmp x0, #(INITIAL + 1)
    b.ne .Lfailed
    mov x0, #LAST_WORD
    mov x1, #1
    bl vesper_refinement_saturating_add_u64
    cmn x0, #1
    b.ne .Lfailed

    mov x0, #INITIAL
    str x0, [sp]
    mov x0, sp
    mov x1, #LAST_WORD
    bl vesper_refinement_replace
    cmp x0, #INITIAL
    b.ne .Lfailed
    ldr x2, [sp]
    cmn x2, #1
    b.ne .Lfailed

    mov x0, sp
    mov x1, #0
    bl vesper_refinement_add_if
    cmn x0, #1
    b.ne .Lfailed
    ldr x2, [sp]
    cmn x2, #1
    b.ne .Lfailed
    mov x0, sp
    mov x1, #1
    bl vesper_refinement_add_if
    cmn x0, #1
    b.ne .Lfailed
    ldr x2, [sp]
    cbnz x2, .Lfailed

    mov x0, sp
    mov x1, #INITIAL
    bl vesper_refinement_guarded
    cbnz x0, .Lfailed
    ldr x2, [sp]
    cmp x2, #INITIAL
    b.ne .Lfailed
    mov x0, sp
    mov x1, #0
    bl vesper_refinement_guarded
    cmp x0, #INITIAL
    b.ne .Lfailed
    ldr x2, [sp]
    cmp x2, #INITIAL
    b.ne .Lfailed

    mov x0, #SUCCESS
    b .Lexit
.Lfailed:
    mov x0, #FAILURE
.Lexit:
    add sp, sp, #STACK_SLOT
    mov x8, #SYS_EXIT
    svc #0
.size _start, . - _start
