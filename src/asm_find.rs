//! Busca de substring de bytes. Em x86-64 usa Assembly (System V ABI);
//! em outras arquiteturas cai para uma versão em Rust puro.

#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    r#"
    .text
    .global mini_find
    .type mini_find,@function
    // rdi = hay, rsi = hay_len, rdx = needle, rcx = needle_len
    // retorna rax = índice da primeira ocorrência, ou -1
mini_find:
    test rcx, rcx
    jz .Lmf_empty
    cmp rcx, rsi
    ja .Lmf_none
    mov r8, rsi
    sub r8, rcx              // r8 = último início possível
    xor r9d, r9d             // r9 = i
.Lmf_outer:
    cmp r9, r8
    ja .Lmf_none
    mov al, byte ptr [rdi + r9]
    cmp al, byte ptr [rdx]
    jne .Lmf_next
    mov r10d, 1              // r10 = j
.Lmf_inner:
    cmp r10, rcx
    jae .Lmf_found
    lea r11, [r9 + r10]
    mov al, byte ptr [rdi + r11]
    cmp al, byte ptr [rdx + r10]
    jne .Lmf_next
    inc r10
    jmp .Lmf_inner
.Lmf_found:
    mov rax, r9
    ret
.Lmf_next:
    inc r9
    jmp .Lmf_outer
.Lmf_none:
    mov rax, -1
    ret
.Lmf_empty:
    xor eax, eax
    ret
    .size mini_find, .-mini_find
"#
);

#[cfg(target_arch = "x86_64")]
extern "C" {
    fn mini_find(hay: *const u8, hay_len: usize, needle: *const u8, needle_len: usize) -> isize;
}

/// Índice da primeira ocorrência de `needle` em `hay`.
pub fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: os ponteiros e comprimentos vêm de slices válidos, e a rotina
        // só lê dentro de [0, len) de cada um.
        let r = unsafe { mini_find(hay.as_ptr(), hay.len(), needle.as_ptr(), needle.len()) };
        if r < 0 { None } else { Some(r as usize) }
    }
    #[cfg(not(target_arch = "x86_64"))]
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
