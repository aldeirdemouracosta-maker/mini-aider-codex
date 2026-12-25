//! Repo map simplificado (o do Aider usa tree-sitter e ranking de grafo;
//! aqui só extraímos definições por prefixo de linha).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFS: &[&str] = &[
    "pub fn ",
    "fn ",
    "pub struct ",
    "struct ",
    "pub enum ",
    "enum ",
    "pub trait ",
    "trait ",
    "impl ",
    "def ",
    "class ",
    "function ",
    "export function ",
];

pub fn build(root: &Path) -> String {
    let mut out = String::new();
    match git_files(root) {
        Some(files) => {
            for f in files {
                if !f.iter().any(|part| skipped(&part.to_string_lossy())) {
                    add_file(&root.join(&f), &f, &mut out);
                }
            }
        }
        None => walk(root, root, &mut out),
    }
    out
}

fn skipped(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

/// Arquivos que o git não ignora (rastreados e novos), relativos a `root`.
/// `None` se não der para perguntar ao git; aí a pasta é percorrida inteira.
fn git_files(root: &Path) -> Option<Vec<PathBuf>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut files: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(PathBuf::from)
        .collect();
    // Lista vazia numa subpasta: ela mesma pode estar ignorada pelo repositório de cima.
    if files.is_empty() && !root.join(".git").exists() {
        return None;
    }
    files.sort();
    files.dedup();
    Some(files)
}

fn walk(root: &Path, dir: &Path, out: &mut String) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if skipped(&e.file_name().to_string_lossy()) {
            continue;
        }
        if p.is_dir() {
            walk(root, &p, out);
        } else {
            add_file(&p, p.strip_prefix(root).unwrap_or(&p), out);
        }
    }
}

fn add_file(path: &Path, shown: &Path, out: &mut String) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let defs: Vec<&str> = text
        .lines()
        .filter(|l| DEFS.iter().any(|d| l.trim_start().starts_with(d)))
        .map(|l| l.trim_end().trim_end_matches('{').trim_end())
        .collect();
    if !defs.is_empty() {
        out.push_str(&format!("{}:\n", shown.display()));
        for d in defs {
            out.push_str(&format!("  {d}\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("repomap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.rs"), "fn visivel() {}\n").unwrap();
        fs::write(dir.join("resposta.txt"), "fn ignorada() {}\n").unwrap();
        fs::write(dir.join("sub/b.rs"), "fn dentro() {}\n").unwrap();
        dir
    }

    #[test]
    fn respeita_o_gitignore() {
        let dir = temp("git");
        fs::write(dir.join(".gitignore"), "resposta.txt\n").unwrap();
        let ok = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(ok.success());
        let map = build(&dir);
        // arquivos novos, ainda sem commit, continuam no mapa
        assert!(map.contains("visivel") && map.contains("dentro"), "{map}");
        assert!(!map.contains("ignorada"), "{map}");
        // a partir de uma subpasta, os caminhos são relativos a ela
        assert!(build(&dir.join("sub")).starts_with("b.rs:"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sem_git_percorre_a_pasta() {
        let dir = temp("sem-git");
        let map = build(&dir);
        assert!(map.contains("visivel") && map.contains("ignorada"), "{map}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
