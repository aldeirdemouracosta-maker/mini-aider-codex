//! Blocos SEARCH/REPLACE (formato do Aider) e política de caminhos (ideia do sandbox do Codex).

use crate::asm_find::find_bytes;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq)]
pub struct Edit {
    pub path: String,
    pub search: String,
    pub replace: String,
}

const HEAD: &str = "<<<<<<< SEARCH";
const DIV: &str = "=======";
const TAIL: &str = ">>>>>>> REPLACE";

/// Lê a resposta do modelo. Cada bloco é: linha com o caminho do arquivo,
/// depois `<<<<<<< SEARCH`, o texto antigo, `=======`, o novo, `>>>>>>> REPLACE`.
pub fn parse_edits(reply: &str) -> Result<Vec<Edit>, String> {
    let lines: Vec<&str> = reply.lines().collect();
    let mut edits = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_end() != HEAD {
            i += 1;
            continue;
        }
        let path = lines[..i]
            .iter()
            .rev()
            .map(|l| l.trim().trim_matches('`').trim())
            .find(|l| !l.is_empty() && !l.starts_with("```"))
            .ok_or("bloco SEARCH sem nome de arquivo antes dele")?
            .to_string();
        let mut j = i + 1;
        let mut search = Vec::new();
        while j < lines.len() && lines[j].trim_end() != DIV {
            search.push(lines[j]);
            j += 1;
        }
        if j >= lines.len() {
            return Err(format!("bloco de {path}: faltou '{DIV}'"));
        }
        j += 1;
        let mut replace = Vec::new();
        while j < lines.len() && lines[j].trim_end() != TAIL {
            replace.push(lines[j]);
            j += 1;
        }
        if j >= lines.len() {
            return Err(format!("bloco de {path}: faltou '{TAIL}'"));
        }
        edits.push(Edit {
            path,
            search: join(&search),
            replace: join(&replace),
        });
        i = j + 1;
    }
    Ok(edits)
}

fn join(lines: &[&str]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        let mut s = lines.join("\n");
        s.push('\n');
        s
    }
}

/// Recusa caminhos absolutos ou que saiam da raiz (`..`).
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err(format!("caminho absoluto recusado: {rel}"));
    }
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("caminho fora da raiz recusado: {rel}")),
        }
    }
    Ok(root.join(p))
}

/// Quantas linhas a edição tira do arquivo (SEARCH tem mais linhas que REPLACE).
/// Zero se a edição só cria, mantém ou aumenta o texto.
pub fn removed_lines(e: &Edit) -> usize {
    if e.search.is_empty() {
        return 0;
    }
    e.search
        .lines()
        .count()
        .saturating_sub(e.replace.lines().count())
}

/// Aplica uma edição ao texto. SEARCH vazio cria/anexa conteúdo.
/// A ocorrência precisa existir e ser única, senão a edição é recusada.
pub fn apply_to_text(original: &str, e: &Edit) -> Result<String, String> {
    if e.search.is_empty() {
        return Ok(format!("{original}{}", e.replace));
    }
    let hay = original.as_bytes();
    let needle = e.search.as_bytes();
    let first = find_bytes(hay, needle)
        .ok_or_else(|| format!("{}: o trecho SEARCH não foi encontrado", e.path))?;
    let after = first + needle.len();
    if find_bytes(&hay[first + 1..], needle).is_some() {
        return Err(format!(
            "{}: o trecho SEARCH aparece mais de uma vez; inclua mais contexto",
            e.path
        ));
    }
    Ok(format!(
        "{}{}{}",
        &original[..first],
        e.replace,
        &original[after..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = "Vou trocar a saudação.\n\nsrc/a.txt\n<<<<<<< SEARCH\nola\n=======\nolá, mundo\n>>>>>>> REPLACE\n";

    #[test]
    fn parse_e_aplica() {
        let ed = parse_edits(REPLY).unwrap();
        assert_eq!(ed.len(), 1);
        assert_eq!(ed[0].path, "src/a.txt");
        assert_eq!(
            apply_to_text("x\nola\ny\n", &ed[0]).unwrap(),
            "x\nolá, mundo\ny\n"
        );
    }

    #[test]
    fn recusa_ausente_e_ambiguo() {
        let ed = parse_edits(REPLY).unwrap();
        assert!(apply_to_text("nada\n", &ed[0]).is_err());
        assert!(apply_to_text("ola\nola\n", &ed[0]).is_err());
    }

    #[test]
    fn bloco_incompleto() {
        assert!(parse_edits("f.txt\n<<<<<<< SEARCH\na\n=======\nb\n").is_err());
    }

    #[test]
    fn conta_linhas_removidas() {
        let mk = |s: &str, r: &str| Edit {
            path: "a".into(),
            search: s.into(),
            replace: r.into(),
        };
        // o caso real: o modelo trocou 1 linha e apagou 2 junto
        assert_eq!(removed_lines(&mk("a\nb\nc\n", "A\n")), 2);
        assert_eq!(removed_lines(&mk("a\nb\n", "A\nB\n")), 0);
        assert_eq!(removed_lines(&mk("a\n", "A\nB\nC\n")), 0);
        assert_eq!(removed_lines(&mk("", "novo\n")), 0);
        // apagar tudo de propósito também conta como remoção
        assert_eq!(removed_lines(&mk("a\nb\n", "")), 2);
    }

    #[test]
    fn caminhos_perigosos() {
        let r = Path::new("/repo");
        assert!(safe_path(r, "../x").is_err());
        assert!(safe_path(r, "/etc/passwd").is_err());
        assert!(safe_path(r, "a/b.rs").is_ok());
    }
}
