.text

.globl sharp_memcpy
.globl sharp_memmove
.type sharp_memcpy, @function
.type sharp_memmove, @function
sharp_memcpy:
sharp_memmove:
    mov %rdi, %rax
    cmp $16, %rdx
    jbe 5f
    cmp $32, %rdx
    ja 4f
    movups (%rsi), %xmm0
    movups -16(%rsi,%rdx), %xmm1
    movups %xmm0, (%rdi)
    movups %xmm1, -16(%rdi,%rdx)
    ret
4:  cmp $64, %rdx
    ja 8f
    movups (%rsi), %xmm0
    movups 16(%rsi), %xmm1
    movups -32(%rsi,%rdx), %xmm2
    movups -16(%rsi,%rdx), %xmm3
    movups %xmm0, (%rdi)
    movups %xmm1, 16(%rdi)
    movups %xmm2, -32(%rdi,%rdx)
    movups %xmm3, -16(%rdi,%rdx)
    ret
5:  cmp $8, %rdx
    jb 6f
    mov (%rsi), %rcx
    mov -8(%rsi,%rdx), %r8
    mov %rcx, (%rdi)
    mov %r8, -8(%rdi,%rdx)
    ret
6:  cmp $4, %rdx
    jb 7f
    mov (%rsi), %ecx
    mov -4(%rsi,%rdx), %r8d
    mov %ecx, (%rdi)
    mov %r8d, -4(%rdi,%rdx)
    ret
7:  test %rdx, %rdx
    jz 9f
    mov %rdx, %r10
    shr $1, %r10
    movzbl (%rsi), %ecx
    movzbl (%rsi,%r10), %r9d
    movzbl -1(%rsi,%rdx), %r8d
    mov %cl, (%rdi)
    mov %r9b, (%rdi,%r10)
    mov %r8b, -1(%rdi,%rdx)
9:  ret
8:  cmp $512, %rdx
    jb sharp_bionic_memmove
    cmp $8192, %rdx
    jb 3f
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
