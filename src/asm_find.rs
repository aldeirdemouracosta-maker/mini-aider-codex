//! Busca de substring de bytes. Em Linux x86-64 usa Assembly (System V ABI, diretivas ELF);
//! nos demais sistemas e arquiteturas cai para uma versão em Rust puro.

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
std::arch::global_asm!(
    r#"
    .text
    .global mini_find
    .type mini_find,@function
    // rdi = hay, rsi = hay_len, rdx = needle, rcx = needle_len
    // retorna rax = índice da primeira ocorrência, ou -1
    // Varre 16 bytes por vez (SSE2) procurando o primeiro byte do needle,
    // confere o resto nos candidatos e termina com um laço escalar.
mini_find:
    test rcx, rcx
    jz .Lmf_empty
    cmp rcx, rsi
    ja .Lmf_early_none       // antes do push rbx: não pode passar por pop
    push rbx
    mov r8, rsi
    sub r8, rcx              // r8 = último início possível
    xor r9d, r9d             // r9 = i
    movzx eax, byte ptr [rdx]
    movd xmm1, eax
    punpcklbw xmm1, xmm1
    punpcklwd xmm1, xmm1
    pshufd xmm1, xmm1, 0     // xmm1 = primeiro byte do needle em todas as 16 posições
.Lmf_simd:
    lea r10, [r9 + 16]
    cmp r10, rsi
    ja .Lmf_scalar           // não cabem mais 16 bytes
    movdqu xmm0, xmmword ptr [rdi + r9]
    pcmpeqb xmm0, xmm1
    pmovmskb eax, xmm0       // eax = máscara de candidatos
.Lmf_bits:
    test eax, eax
    jz .Lmf_simd_next
    bsf r10d, eax
    lea r11, [r9 + r10]      // r11 = posição candidata
    cmp r11, r8
    ja .Lmf_none             // passou do último início possível
    mov r10d, 1              // r10 = j
.Lmf_verify:
    cmp r10, rcx
    jae .Lmf_hit
    lea rbx, [r11 + r10]
    mov bl, byte ptr [rdi + rbx]
    cmp bl, byte ptr [rdx + r10]
    jne .Lmf_cand_next
    inc r10
    jmp .Lmf_verify
.Lmf_cand_next:
    lea r10d, [rax - 1]
    and eax, r10d            // apaga o bit mais baixo
    jmp .Lmf_bits
.Lmf_simd_next:
    add r9, 16
    jmp .Lmf_simd
.Lmf_hit:
    mov rax, r11
    jmp .Lmf_ret
.Lmf_scalar:
    cmp r9, r8
    ja .Lmf_none
    movzx eax, byte ptr [rdi + r9]
    cmp al, byte ptr [rdx]
    jne .Lmf_scalar_next
    mov r10d, 1
.Lmf_sv:
    cmp r10, rcx
    jae .Lmf_scalar_hit
    lea r11, [r9 + r10]
    mov al, byte ptr [rdi + r11]
    cmp al, byte ptr [rdx + r10]
    jne .Lmf_scalar_next
    inc r10
    jmp .Lmf_sv
.Lmf_scalar_hit:
    mov rax, r9
    jmp .Lmf_ret
.Lmf_scalar_next:
    inc r9
    jmp .Lmf_scalar
.Lmf_none:
    mov rax, -1
.Lmf_ret:
    pop rbx
    ret
.Lmf_early_none:
    mov rax, -1
    ret
.Lmf_empty:
    xor eax, eax
    ret
    .size mini_find, .-mini_find
"#
);

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
extern "C" {
    fn mini_find(hay: *const u8, hay_len: usize, needle: *const u8, needle_len: usize) -> isize;
}

/// Índice da primeira ocorrência de `needle` em `hay`.
pub fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    {
        // SAFETY: os ponteiros e comprimentos vêm de slices válidos, e a rotina
        // só lê dentro de [0, len) de cada um.
        let r = unsafe { mini_find(hay.as_ptr(), hay.len(), needle.as_ptr(), needle.len()) };
        if r < 0 {
            None
        } else {
            Some(r as usize)
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    {
        if needle.is_empty() {
            return Some(0);
        }
        hay.windows(needle.len()).position(|w| w == needle)
    }
}

/// Versão de referência em Rust, usada nos testes para conferir o Assembly.
#[cfg(test)]
pub fn find_bytes_ref(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casos_basicos() {
        assert_eq!(find_bytes(b"hello world", b"world"), Some(6));
        assert_eq!(find_bytes(b"hello", b"xyz"), None);
        assert_eq!(find_bytes(b"abc", b""), Some(0));
        assert_eq!(find_bytes(b"ab", b"abc"), None);
        assert_eq!(find_bytes(b"aaab", b"aab"), Some(1));
        assert_eq!(find_bytes(b"abc", b"c"), Some(2));
        assert_eq!(find_bytes(b"", b"a"), None);
    }

    #[test]
    fn varredura_exaustiva_pequena() {
        // todas as combinações de hay (alfabeto {a,b}) até 12 bytes e needles até 4
        for hl in 0..=12usize {
            for hm in 0..(1u32 << hl) {
                let hay: Vec<u8> = (0..hl)
                    .map(|b| if hm >> b & 1 == 1 { b'b' } else { b'a' })
                    .collect();
                for nl in 0..=4usize {
                    for nm in 0..(1u32 << nl) {
                        let nd: Vec<u8> = (0..nl)
                            .map(|b| if nm >> b & 1 == 1 { b'b' } else { b'a' })
                            .collect();
                        assert_eq!(
                            find_bytes(&hay, &nd),
                            find_bytes_ref(&hay, &nd),
                            "hay={hay:?} nd={nd:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn limites_do_simd() {
        // ocorrência em cada posição, para tamanhos ao redor de múltiplos de 16
        for hl in [15usize, 16, 17, 31, 32, 33, 47, 48, 49, 64, 100] {
            for nl in [1usize, 2, 3, 16, 17] {
                if nl > hl {
                    continue;
                }
                for pos in 0..=(hl - nl) {
                    let mut hay = vec![b'x'; hl];
                    for k in 0..nl {
                        hay[pos + k] = b'a' + (k as u8 % 7);
                    }
                    let nd: Vec<u8> = hay[pos..pos + nl].to_vec();
                    assert_eq!(
                        find_bytes(&hay, &nd),
                        Some(pos),
                        "hl={hl} nl={nl} pos={pos}"
                    );
                }
            }
        }
    }

    #[test]
    fn confere_com_referencia() {
        let hay: Vec<u8> = (0..2000u32).map(|i| (i * 7 % 5) as u8 + b'a').collect();
        for len in 1..6 {
            for start in (0..hay.len() - len).step_by(37) {
                let needle = &hay[start..start + len];
                assert_eq!(find_bytes(&hay, needle), find_bytes_ref(&hay, needle));
            }
        }
        assert_eq!(find_bytes(&hay, b"zzz"), find_bytes_ref(&hay, b"zzz"));
    }
}
