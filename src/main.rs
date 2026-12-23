mod asm_find;
mod edit;
mod repomap;

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;

fn usage() -> ! {
    eprintln!(
        "uso:\n  mini-aider-codex map [DIR]\n  mini-aider-codex apply [--root DIR] [--dry-run] [ARQUIVO_DA_RESPOSTA|-]\n\
         \n`apply` lê uma resposta de modelo com blocos SEARCH/REPLACE (stdin se '-'),\n\
         aplica no repositório git em DIR e faz um commit automático."
    );
    std::process::exit(2)
}

fn git(root: &PathBuf, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).to_string())
    }
}

fn apply(args: &[String]) -> Result<(), String> {
    let mut root = PathBuf::from(".");
    let mut dry = false;
    let mut input = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = PathBuf::from(it.next().ok_or("--root precisa de valor")?),
            "--dry-run" => dry = true,
            other => input = Some(other.to_string()),
        }
    }
    let reply = match input.as_deref() {
        Some("-") | None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
            s
        }
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
    };
    let edits = edit::parse_edits(&reply)?;
    if edits.is_empty() {
        return Err("nenhum bloco SEARCH/REPLACE encontrado".into());
    }

    // Tudo-ou-nada: calcula todos os resultados antes de escrever qualquer arquivo.
    let mut staged: Vec<(PathBuf, String, String)> = Vec::new();
    for e in &edits {
        let path = edit::safe_path(&root, &e.path)?;
        let current = staged
            .iter()
            .rev()
            .find(|(p, _, _)| *p == path)
            .map(|(_, _, new)| new.clone())
            .unwrap_or_else(|| std::fs::read_to_string(&path).unwrap_or_default());
        let new = edit::apply_to_text(&current, e)?;
        staged.push((path, e.path.clone(), new));
    }
    if dry {
        for (_, name, _) in &staged {
            println!("[dry-run] editaria {name}");
        }
        return Ok(());
    }
    let mut names: Vec<String> = Vec::new();
    for (path, name, new) in &staged {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, new).map_err(|e| e.to_string())?;
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let mut add: Vec<&str> = vec!["add", "--"];
    add.extend(names.iter().map(String::as_str));
    git(&root, &add)?;
    let msg = format!("mini-aider-codex: edita {}", names.join(", "));
    git(&root, &["commit", "-q", "-m", &msg])?;
    println!("{} edição(ões) aplicada(s) e commitada(s): {}", edits.len(), names.join(", "));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("map") => {
            let dir = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("."));
            print!("{}", repomap::build(&dir));
            Ok(())
        }
        Some("apply") => apply(&args[1..]),
        _ => usage(),
    };
    if let Err(e) = res {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}
