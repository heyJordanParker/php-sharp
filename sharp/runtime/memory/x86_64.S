.text

.globl sharp_memcpy
.globl sharp_memmove
.type sharp_memcpy, @function
.type sharp_memmove, @function
sharp_memcpy:
sharp_memmove:
    cmp $512, %rdx
    jb sharp_bionic_memmove
    cmp $8192, %rdx
    jb 3f
    mov %rdi, %rax
    sub %rsi, %rax
    cmp %rdx, %rax
    jb 3f
    neg %rax
    cmp %rdx, %rax
    jb 3f
    mov %rdi, %rax
1:  test $7, %edi
    jz 2f
    movsb
    dec %rdx
    jmp 1b
2:  mov %rdx, %rcx
    shr $3, %rcx
    rep movsq
    mov %edx, %ecx
    and $7, %ecx
    rep movsb
    ret
3:  jmp *sharp_wide_move(%rip)
.size sharp_memcpy, . - sharp_memcpy
.size sharp_memmove, . - sharp_memmove

.globl sharp_memset
.type sharp_memset, @function
sharp_memset:
    cmp $2048, %rdx
    jb sharp_bionic_memset
    movzbl %sil, %eax
    movabs $0x0101010101010101, %rcx
    imul %rcx, %rax
    mov %rax, (%rdi)
    mov %rax, 8(%rdi)
    mov %rax, -16(%rdi,%rdx)
    mov %rax, -8(%rdi,%rdx)
    mov %rdi, %r8
    lea (%rdi,%rdx), %rcx
    add $16, %rdi
    and $-16, %rdi
    sub %rdi, %rcx
    shr $3, %rcx
    rep stosq
    mov %r8, %rax
    ret
.size sharp_memset, . - sharp_memset

.section .note.GNU-stack, "", @progbits
