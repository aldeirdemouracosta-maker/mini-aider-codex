mod asm_find;
mod config;
mod edit;
mod llm;
mod repomap;
mod whole;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn usage() -> ! {
    eprintln!(
        "uso:\n  mini-aider-codex map [DIR]\n  mini-aider-codex apply [--root DIR] [--dry-run] [--allow-shrink] [ARQUIVO_DA_RESPOSTA|-]\n\
  mini-aider-codex config [--config ARQUIVO] [--init]\n  mini-aider-codex chat [--root DIR] [--config ARQUIVO] [--file F]... [--apply] [--no-stream] [--allow-shrink] [--whole] \"pedido\"\n\
         \n`apply` lê uma resposta de modelo com blocos SEARCH/REPLACE (stdin se '-'),\n\
         aplica no repositório git em DIR e faz um commit automático."
    );
    std::process::exit(2)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).to_string())
    }
}

fn apply(args: &[String]) -> Result<(), String> {
    let mut root = PathBuf::from(".");
    let mut dry = false;
    let mut allow_shrink = false;
    let mut input = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = PathBuf::from(it.next().ok_or("--root precisa de valor")?),
            "--dry-run" => dry = true,
            "--allow-shrink" => allow_shrink = true,
            other => input = Some(other.to_string()),
        }
    }
    let reply = match input.as_deref() {
        Some("-") | None => {
            let mut s = String::new();
            std::io::stdin()
                .read_to_string(&mut s)
                .map_err(|e| e.to_string())?;
            s
        }
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
    };
    apply_reply(&root, dry, allow_shrink, &reply)
}

fn apply_reply(root: &Path, dry: bool, allow_shrink: bool, reply: &str) -> Result<(), String> {
    let root = root.to_path_buf();
    let edits = edit::parse_edits(reply)?;
    if edits.is_empty() {
        return Err("nenhum bloco SEARCH/REPLACE encontrado".into());
    }

    // Tudo-ou-nada: calcula todos os resultados antes de escrever qualquer arquivo.
    let mut staged: Vec<(PathBuf, String, String)> = Vec::new();
    for e in &edits {
        let path = edit::safe_path(&root, &e.path)?;
        let gone = edit::removed_lines(e);
        if gone > 0 && !allow_shrink {
            return Err(format!(
                "{}: a edição removeria {gone} linha(s) (SEARCH tem {}, REPLACE tem {}); \
                 parece que o modelo omitiu código. Use --allow-shrink se for isso mesmo.",
                e.path,
                e.search.lines().count(),
                e.replace.lines().count()
            ));
        }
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
    let names = write_and_commit(&root, &staged)?;
    println!(
        "{} edição(ões) aplicada(s) e commitada(s): {}",
        edits.len(),
        names.join(", ")
    );
    Ok(())
}

/// Grava todos os arquivos preparados e faz um único commit. Devolve os nomes distintos.
fn write_and_commit(
    root: &Path,
    staged: &[(PathBuf, String, String)],
) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    for (path, name, new) in staged {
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
    git(root, &add)?;
    let msg = format!("mini-aider-codex: edita {}", names.join(", "));
    git(root, &["commit", "-q", "-m", &msg])?;
    Ok(names)
}

/// Pergunta no terminal. Sem resposta (stdin fechado) vale "não".
fn confirm(question: &str) -> Result<bool, String> {
    use std::io::Write;
    eprint!("{question}");
    std::io::stderr().flush().map_err(|e| e.to_string())?;
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "s" | "sim"))
}

/// O modelo ignorou SEARCH/REPLACE e mandou um dos arquivos pedidos inteiro?
fn ignored_format(reply: &str, files: &[String]) -> Result<bool, String> {
    if files.is_empty() || !edit::parse_edits(reply)?.is_empty() {
        return Ok(false);
    }
    Ok(!whole::parse_whole(reply)?.is_empty())
}

/// Modo whole: o modelo devolveu arquivos inteiros. Só aceitamos arquivos passados com --file.
fn apply_whole(
    root: &Path,
    reply: &str,
    allowed: &[String],
    allow_shrink: bool,
    do_apply: bool,
    fallback: bool,
) -> Result<(), String> {
    let blocks = whole::parse_whole(reply)?;
    if blocks.is_empty() {
        return Err("nenhum bloco de arquivo inteiro encontrado".into());
    }
    let norm = |s: &str| s.strip_prefix("./").unwrap_or(s).to_string();
    let mut staged: Vec<(PathBuf, String, String)> = Vec::new();
    for b in blocks {
        if !allowed.iter().any(|f| norm(f) == b.path) {
            return Err(format!(
                "{}: o modelo propôs um arquivo que você não passou com --file; recusado",
                b.path
            ));
        }
        let path = edit::safe_path(root, &b.path)?;
        let old = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", b.path))?;
        if old == b.content {
            println!("{}: sem mudanças", b.path);
            continue;
        }
        if whole::shrinks(&old, &b.content) && !allow_shrink {
            return Err(format!(
                "{}: o arquivo encolheria de {} para {} linhas; parece resposta incompleta. \
                 Use --allow-shrink se for isso mesmo que você quer.",
                b.path,
                old.lines().count(),
                b.content.lines().count()
            ));
        }
        // Na reserva o modelo não prometeu o arquivo completo: nenhuma linha pode sumir.
        let (before, after) = (old.lines().count(), b.content.lines().count());
        if fallback && after < before && !allow_shrink {
            return Err(format!(
                "{}: o arquivo iria de {before} para {after} linhas; pode ser só um trecho. \
                 Use --allow-shrink se for isso mesmo que você quer.",
                b.path
            ));
        }
        println!("--- {}", b.path);
        print!("{}", whole::diff(&old, &b.content));
        staged.push((path, b.path, b.content));
    }
    if staged.is_empty() {
        println!("nada a aplicar");
        return Ok(());
    }
    if !do_apply {
        println!("(sem --apply: nada foi gravado)");
        return Ok(());
    }
    if fallback && !confirm("Gravar e commitar estas mudanças? [s/N] ")? {
        return Err("não confirmado; nada foi gravado".into());
    }
    let names = write_and_commit(root, &staged)?;
    println!("arquivo(s) gravado(s) e commitado(s): {}", names.join(", "));
    Ok(())
}

fn chat(args: &[String]) -> Result<(), String> {
    let mut root = PathBuf::from(".");
    let mut cfg_path: Option<PathBuf> = None;
    let mut files: Vec<String> = Vec::new();
    let mut do_apply = false;
    let mut stream = true;
    let mut whole_mode = false;
    let mut allow_shrink = false;
    let mut prompt: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = PathBuf::from(it.next().ok_or("--root precisa de valor")?),
            "--config" => {
                cfg_path = Some(PathBuf::from(it.next().ok_or("--config precisa de valor")?))
            }
            "--file" => files.push(it.next().ok_or("--file precisa de valor")?.clone()),
            "--apply" => do_apply = true,
            "--no-stream" => stream = false,
            "--whole" => whole_mode = true,
            "--allow-shrink" => allow_shrink = true,
            other => prompt = Some(other.to_string()),
        }
    }
    let prompt = prompt.ok_or("faltou o pedido entre aspas")?;
    if whole_mode && files.is_empty() {
        return Err(
            "--whole exige ao menos um --file (só esses arquivos podem ser reescritos)".into(),
        );
    }
    let system = if whole_mode {
        whole::SYSTEM_WHOLE
    } else {
        llm::SYSTEM
    };
    let cfg = config::load(cfg_path.as_deref())?;
    let mut user = format!("Mapa do repositório:\n{}\n", repomap::build(&root));
    for f in &files {
        let path = edit::safe_path(&root, f)?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{f}: {e}"))?;
        user.push_str(&format!("\n{f}\n```\n{text}```\n"));
    }
    user.push_str(&format!("\nPedido: {prompt}\n"));
    eprintln!("[{} @ {} / {}]", cfg.provider, cfg.base_url, cfg.model);
    let reply = if stream {
        use std::io::Write;
        let r = llm::chat_stream(&cfg, system, &user, &mut |p| {
            print!("{p}");
            let _ = std::io::stdout().flush();
        })?;
        println!();
        r
    } else {
        let r = llm::chat(&cfg, system, &user)?;
        println!("{r}");
        r
    };
    if whole_mode {
        apply_whole(&root, &reply, &files, allow_shrink, do_apply, false)?;
    } else if ignored_format(&reply, &files)? {
        eprintln!("o modelo ignorou SEARCH/REPLACE; lendo a resposta como arquivo inteiro");
        apply_whole(&root, &reply, &files, allow_shrink, do_apply, true)?;
    } else if do_apply {
        apply_reply(&root, false, allow_shrink, &reply)?;
    }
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
        Some("chat") => chat(&args[1..]),
        Some("config") => {
            if args.iter().any(|a| a == "--init") {
                let p = std::path::Path::new("mini-aider.conf");
                if p.exists() {
                    Err("mini-aider.conf já existe; não sobrescrevi".to_string())
                } else {
                    std::fs::write(p, config::EXEMPLO)
                        .map_err(|e| e.to_string())
                        .map(|_| println!("criado mini-aider.conf"))
                }
            } else {
                let path = args
                    .iter()
                    .position(|a| a == "--config")
                    .and_then(|i| args.get(i + 1))
                    .map(PathBuf::from);
                config::load(path.as_deref()).map(|c| print!("{}", config::describe(&c)))
            }
        }
        _ => usage(),
    };
    if let Err(e) = res {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_formato_ignorado() {
        let files = vec!["a.rs".to_string()];
        let whole = "a.rs\n```\nfn a() {}\n```\n";
        let sr = "a.rs\n<<<<<<< SEARCH\nx\n=======\ny\n>>>>>>> REPLACE\n";
        assert!(ignored_format(whole, &files).unwrap());
        assert!(!ignored_format(sr, &files).unwrap());
        assert!(!ignored_format("só uma explicação", &files).unwrap());
        // sem --file não há reserva
        assert!(!ignored_format(whole, &[]).unwrap());
        // resposta cortada é erro, não reserva
        assert!(ignored_format("a.rs\n```\nfn a() {", &files).is_err());
    }
}
