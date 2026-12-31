.text

.globl sharp_memcpy
.globl sharp_memmove
.type sharp_memcpy, @function
.type sharp_memmove, @function
sharp_memcpy:
sharp_memmove:
    mov %rdi, %rax
    cmp $16, %rdx
    jbe 4f
    cmp $32, %rdx
    ja 1f
    movups (%rsi), %xmm0
    movups -16(%rsi,%rdx), %xmm1
    movups %xmm0, (%rdi)
    movups %xmm1, -16(%rdi,%rdx)
    ret
1:  cmp $64, %rdx
    ja 2f
    movups (%rsi), %xmm0
    movups 16(%rsi), %xmm1
    movups -32(%rsi,%rdx), %xmm2
    movups -16(%rsi,%rdx), %xmm3
    movups %xmm0, (%rdi)
    movups %xmm1, 16(%rdi)
    movups %xmm2, -32(%rdi,%rdx)
    movups %xmm3, -16(%rdi,%rdx)
    ret
2:  cmp $128, %rdx
    ja 3f
    movups (%rsi), %xmm0
    movups 16(%rsi), %xmm1
    movups 32(%rsi), %xmm2
    movups 48(%rsi), %xmm3
    movups -64(%rsi,%rdx), %xmm4
    movups -48(%rsi,%rdx), %xmm5
    movups -32(%rsi,%rdx), %xmm6
    movups -16(%rsi,%rdx), %xmm7
    movups %xmm0, (%rdi)
    movups %xmm1, 16(%rdi)
    movups %xmm2, 32(%rdi)
    movups %xmm3, 48(%rdi)
    movups %xmm4, -64(%rdi,%rdx)
    movups %xmm5, -48(%rdi,%rdx)
    movups %xmm6, -32(%rdi,%rdx)
    movups %xmm7, -16(%rdi,%rdx)
    ret
3:  cmp $256, %rdx
    jb sharp_bionic_memmove
    cmp $2048, %rdx
    jb 9f
    sub %rsi, %rax
    lea -1(%rax,%rdx), %rcx
    lea -1(%rdx,%rdx), %r8
    cmp %r8, %rcx
    jb 9f
    mov %rdi, %rax
    mov (%rsi), %r9
    mov %r9, (%rdi)
    lea 8(%rdi), %rcx
    and $-8, %rcx
    sub %rdi, %rcx
    add %rcx, %rdi
    add %rcx, %rsi
    sub %rcx, %rdx
    mov %rdx, %rcx
    shr $3, %rcx
    rep movsq
    mov %edx, %ecx
    and $7, %ecx
    rep movsb
    ret
4:  cmp $8, %edx
    jb 5f
    mov (%rsi), %rcx
    mov -8(%rsi,%rdx), %r8
    mov %rcx, (%rdi)
    mov %r8, -8(%rdi,%rdx)
    ret
5:  cmp $4, %edx
    jb 6f
    mov (%rsi), %ecx
    mov -4(%rsi,%rdx), %r8d
    mov %ecx, (%rdi)
    mov %r8d, -4(%rdi,%rdx)
    ret
6:  test %edx, %edx
    je 7f
    movzbl -1(%rsi,%rdx), %r8d
    cmp $1, %edx
    je 8f
    movzwl (%rsi), %ecx
    mov %cx, (%rdi)
8:  mov %r8b, -1(%rdi,%rdx)
7:  ret
9:  jmp *sharp_shift(%rip)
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
