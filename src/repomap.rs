//! Repo map simplificado (o do Aider usa tree-sitter e ranking de grafo;
//! aqui só extraímos definições por prefixo de linha).

use std::fs;
use std::path::Path;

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
    walk(root, root, &mut out);
    out
}

fn walk(root: &Path, dir: &Path, out: &mut String) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        if p.is_dir() {
            walk(root, &p, out);
        } else if let Ok(text) = fs::read_to_string(&p) {
            let defs: Vec<&str> = text
                .lines()
                .filter(|l| DEFS.iter().any(|d| l.trim_start().starts_with(d)))
                .map(|l| l.trim_end().trim_end_matches('{').trim_end())
                .collect();
            if !defs.is_empty() {
                out.push_str(&format!(
                    "{}:\n",
                    p.strip_prefix(root).unwrap_or(&p).display()
                ));
                for d in defs {
                    out.push_str(&format!("  {d}\n"));
                }
            }
        }
    }
}
