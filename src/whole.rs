//! Modo "whole": o modelo devolve o arquivo inteiro num bloco de código, logo depois de uma
//! linha com o caminho. É mais tolerante com modelos que não seguem SEARCH/REPLACE, mas
//! o modelo pode cortar partes do arquivo sem querer, então mostramos um diff e recusamos
//! respostas truncadas ou que encolhem o arquivo de forma suspeita.

#[derive(Debug, PartialEq)]
pub struct WholeFile {
    pub path: String,
    pub content: String,
}

pub const SYSTEM_WHOLE: &str = "Você edita código. Responda SOMENTE com os arquivos que mudam, \
cada um com o caminho em uma linha e depois o conteúdo COMPLETO do arquivo dentro de uma cerca de código, \
sem explicações e sem omitir nenhuma linha (nada de \"...\" ou \"resto igual\").\n\
\n\
Exemplo. Pedido: troque 2 por 3 em soma.rs\n\
Resposta:\n\
soma.rs\n\
```\n\
fn main() {\n    let n = 3;\n}\n\
```";

fn clean_path(l: &str) -> String {
    let p = l
        .trim()
        .trim_matches(|c| matches!(c, '`' | '*' | ':' | '#' | ' '));
    p.strip_prefix("./").unwrap_or(p).to_string()
}

fn looks_like_path(p: &str) -> bool {
    !p.is_empty() && !p.contains(' ') && (p.contains('.') || p.contains('/'))
}

/// Lê blocos `caminho` + cerca de código. Erro se uma cerca ficar sem fechamento
/// (resposta cortada) ou se o mesmo arquivo aparecer duas vezes.
pub fn parse_whole(reply: &str) -> Result<Vec<WholeFile>, String> {
    let lines: Vec<&str> = reply.lines().collect();
    let mut out: Vec<WholeFile> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].trim_start().starts_with("```") {
            i += 1;
            continue;
        }
        // caminho: última linha não vazia antes da cerca, sem atravessar outra cerca
        let mut path = String::new();
        for l in lines[..i].iter().rev() {
            if l.trim_start().starts_with("```") {
                break;
            }
            if !l.trim().is_empty() {
                path = clean_path(l);
                break;
            }
        }
        let mut j = i + 1;
        let mut body = Vec::new();
        while j < lines.len() && lines[j].trim() != "```" {
            body.push(lines[j]);
            j += 1;
        }
        if looks_like_path(&path) {
            if j >= lines.len() {
                return Err(format!(
                    "{path}: a resposta foi cortada antes de fechar o bloco"
                ));
            }
            if out.iter().any(|f| f.path == path) {
                return Err(format!("{path}: apareceu mais de uma vez na resposta"));
            }
            let mut content = body.join("\n");
            if !body.is_empty() {
                content.push('\n');
            }
            out.push(WholeFile { path, content });
        }
        i = j + 1;
    }
    Ok(out)
}

/// O arquivo encolheu demais? (só vale para arquivos com 10 linhas ou mais)
pub fn shrinks(old: &str, new: &str) -> bool {
    let (o, n) = (old.lines().count(), new.lines().count());
    o >= 10 && n * 2 < o
}

/// Diff de linhas (LCS) com 2 linhas de contexto. Arquivos enormes viram só um resumo.
pub fn diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return format!(
            "(arquivo grande: {} linhas -> {} linhas, diff omitido)\n",
            a.len(),
            b.len()
        );
    }
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            ops.push(('-', a[i]));
            i += 1;
        } else {
            ops.push(('+', b[j]));
            j += 1;
        }
    }
    ops.extend(a[i..].iter().map(|l| ('-', *l)));
    ops.extend(b[j..].iter().map(|l| ('+', *l)));

    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, o)| o.0 != ' ')
        .map(|(k, _)| k)
        .collect();
    let mut out = String::new();
    let mut last_shown: Option<usize> = None;
    for (k, (c, line)) in ops.iter().enumerate() {
        let near = changed.iter().any(|&x| x.abs_diff(k) <= 2);
        if !near {
            continue;
        }
        if let Some(p) = last_shown {
            if k > p + 1 {
                out.push_str("  ...\n");
            }
        }
        out.push_str(&format!("{c} {line}\n"));
        last_shown = Some(k);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basico_e_varios_arquivos() {
        let r = "Claro!\n\nconfig.rs\n```rust\npub const MAX: u32 = 20;\n```\n\n**uso.rs**\n```\nfn a() {\n    assert_eq!(MAX, 20);\n}\n```\n";
        let f = parse_whole(r).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(
            f[0],
            WholeFile {
                path: "config.rs".into(),
                content: "pub const MAX: u32 = 20;\n".into()
            }
        );
        assert_eq!(f[1].path, "uso.rs");
        assert!(f[1].content.ends_with("}\n"));
    }

    #[test]
    fn ignora_cerca_sem_caminho_e_normaliza() {
        // exemplo solto, sem nome de arquivo: ignorado
        assert!(parse_whole("veja:\n```\nlet x = 1;\n```\n")
            .unwrap()
            .is_empty());
        let f = parse_whole("./src/a.rs:\n```\nx\n```\n").unwrap();
        assert_eq!(f[0].path, "src/a.rs");
    }

    #[test]
    fn recusa_truncado_e_duplicado() {
        assert!(parse_whole("a.rs\n```\nfn a() {\n").is_err());
        assert!(parse_whole("a.rs\n```\nx\n```\na.rs\n```\ny\n```\n").is_err());
    }

    #[test]
    fn protecao_de_encolhimento() {
        let grande: String = (0..20).map(|i| format!("l{i}\n")).collect();
        assert!(shrinks(&grande, "l0\nl1\n"));
        assert!(!shrinks(&grande, &grande));
        assert!(!shrinks("a\nb\n", "a\n")); // arquivos pequenos não disparam
    }

    #[test]
    fn diff_mostra_so_o_que_mudou() {
        let old: String = (0..30).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l15\n", "L15\n");
        let d = diff(&old, &new);
        assert!(d.contains("- l15\n") && d.contains("+ L15\n"));
        assert!(d.contains("  l13\n") && d.contains("  l17\n")); // 2 linhas de contexto
        assert!(!d.contains("l0\n") && !d.contains("l29\n")); // longe da mudança: omitido
        assert_eq!(diff("x\n", "x\n"), "");
        // duas mudanças distantes ganham um separador
        let new2 = new.replace("l2\n", "L2\n");
        assert!(diff(&old, &new2).contains("  ...\n"));
    }
}
