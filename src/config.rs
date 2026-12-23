//! Configuração de API local. Arquivo `chave = valor`, sem dependências de parser.
//! Ordem de busca: --config, ./mini-aider.conf, ~/.config/mini-aider/config.
//! Variáveis de ambiente MINI_PROVIDER, MINI_BASE_URL, MINI_MODEL, MINI_API_KEY têm prioridade.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_secs: u64,
    /// Por padrão só aceitamos endpoints em loopback, para não enviar o código a terceiros por engano.
    pub allow_remote: bool,
}

/// Predefinições de servidores locais com API compatível com OpenAI.
pub fn preset(provider: &str) -> Option<(&'static str, &'static str)> {
    match provider {
        "ollama" => Some(("http://127.0.0.1:11434/v1", "qwen2.5-coder")),
        "lmstudio" => Some(("http://127.0.0.1:1234/v1", "local-model")),
        "llamacpp" | "llama" => Some(("http://127.0.0.1:8080/v1", "local-model")),
        _ => None,
    }
}

impl Default for Config {
    fn default() -> Self {
        let (url, model) = preset("ollama").unwrap();
        Config {
            provider: "ollama".into(),
            base_url: url.into(),
            model: model.into(),
            api_key: None,
            timeout_secs: 120,
            allow_remote: false,
        }
    }
}

pub fn parse(text: &str) -> Result<Config, String> {
    let mut kv: Vec<(String, String)> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("linha {}: esperado 'chave = valor'", n + 1))?;
        kv.push((
            k.trim().to_lowercase(),
            v.trim().trim_matches('"').to_string(),
        ));
    }
    let get = |k: &str| {
        kv.iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.clone())
    };
    for (k, _) in &kv {
        if ![
            "provider",
            "base_url",
            "model",
            "api_key",
            "timeout",
            "allow_remote",
        ]
        .contains(&k.as_str())
        {
            return Err(format!("chave desconhecida: {k}"));
        }
    }
    let mut c = Config::default();
    if let Some(p) = get("provider") {
        let (url, model) = preset(&p).ok_or_else(|| {
            format!(
                "provider desconhecido: {p} (use ollama, lmstudio, llamacpp ou defina base_url)"
            )
        })?;
        c.provider = p;
        c.base_url = url.into();
        c.model = model.into();
    }
    if let Some(v) = get("base_url") {
        c.base_url = v;
        c.provider = "custom".into();
    }
    if let Some(v) = get("model") {
        c.model = v;
    }
    if let Some(v) = get("api_key") {
        if !v.is_empty() {
            c.api_key = Some(v);
        }
    }
    if let Some(v) = get("timeout") {
        c.timeout_secs = v.parse().map_err(|_| "timeout inválido")?;
    }
    if let Some(v) = get("allow_remote") {
        c.allow_remote = v == "true";
    }
    Ok(c)
}

fn env_overrides(c: &mut Config) -> Result<(), String> {
    if let Ok(p) = std::env::var("MINI_PROVIDER") {
        let (url, model) = preset(&p).ok_or_else(|| format!("MINI_PROVIDER desconhecido: {p}"))?;
        c.provider = p;
        c.base_url = url.into();
        c.model = model.into();
    }
    if let Ok(v) = std::env::var("MINI_BASE_URL") {
        c.base_url = v;
        c.provider = "custom".into();
    }
    if let Ok(v) = std::env::var("MINI_MODEL") {
        c.model = v;
    }
    if let Ok(v) = std::env::var("MINI_API_KEY") {
        if !v.is_empty() {
            c.api_key = Some(v);
        }
    }
    Ok(())
}

pub fn load(explicit: Option<&Path>) -> Result<Config, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = explicit {
        candidates.push(p.to_path_buf());
    }
    candidates.push(PathBuf::from("mini-aider.conf"));
    if let Ok(h) = std::env::var("HOME") {
        candidates.push(Path::new(&h).join(".config/mini-aider/config"));
    }
    let mut cfg = Config::default();
    for p in &candidates {
        match std::fs::read_to_string(p) {
            Ok(t) => {
                cfg = parse(&t).map_err(|e| format!("{}: {e}", p.display()))?;
                break;
            }
            Err(_) if explicit != Some(p.as_path()) => continue,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    env_overrides(&mut cfg)?;
    check_endpoint(&cfg)?;
    Ok(cfg)
}

/// Divide `http://host:porta/caminho` em (host, porta, caminho). Só aceita http.
pub fn split_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("só http:// é suportado (servidor local, sem TLS): {url}"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].trim_end_matches('/').to_string()),
        None => (rest, String::new()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>()
                .map_err(|_| format!("porta inválida em {url}"))?,
        ),
        None => (hostport.to_string(), 80),
    };
    if host.is_empty() {
        return Err(format!("host vazio em {url}"));
    }
    Ok((host, port, path))
}

pub fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]"
        || host.starts_with("127.")
}

fn check_endpoint(c: &Config) -> Result<(), String> {
    let (host, _, _) = split_url(&c.base_url)?;
    if !c.allow_remote && !is_loopback(&host) {
        return Err(format!(
            "{host} não é loopback; o código do repositório não será enviado para lá. \
             Defina allow_remote = true no arquivo de configuração se for isso mesmo que você quer."
        ));
    }
    Ok(())
}

/// Texto exibido por `config`, sem revelar a chave.
pub fn describe(c: &Config) -> String {
    format!(
        "provider     = {}\nbase_url     = {}\nmodel        = {}\napi_key      = {}\ntimeout      = {}s\nallow_remote = {}\n",
        c.provider, c.base_url, c.model,
        if c.api_key.is_some() { "(definida)" } else { "(nenhuma)" },
        c.timeout_secs, c.allow_remote
    )
}

pub const EXEMPLO: &str = "# mini-aider.conf: API local compatível com OpenAI\n\
# provider: ollama | lmstudio | llamacpp  (ou use base_url)\n\
provider = ollama\n\
model = qwen2.5-coder\n\
# base_url = http://127.0.0.1:11434/v1\n\
# api_key = (a maioria dos servidores locais não precisa)\n\
timeout = 120\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_e_override() {
        let c = parse("provider = lmstudio\nmodel = x\n").unwrap();
        assert_eq!(c.base_url, "http://127.0.0.1:1234/v1");
        assert_eq!(c.model, "x");
        let c = parse("base_url = http://localhost:9000/v1\n").unwrap();
        assert_eq!(c.provider, "custom");
    }

    #[test]
    fn erros() {
        assert!(parse("provider = nuvem\n").is_err());
        assert!(parse("foo = 1\n").is_err());
        assert!(parse("sem igual\n").is_err());
    }

    #[test]
    fn url_e_loopback() {
        assert_eq!(
            split_url("http://127.0.0.1:11434/v1").unwrap(),
            ("127.0.0.1".into(), 11434, "/v1".into())
        );
        assert!(split_url("https://api.exemplo.com/v1").is_err());
        let remoto = Config {
            base_url: "http://10.0.0.5:8000/v1".into(),
            ..Config::default()
        };
        assert!(check_endpoint(&remoto).is_err());
        let ok = Config {
            allow_remote: true,
            ..remoto
        };
        assert!(check_endpoint(&ok).is_ok());
        assert!(check_endpoint(&Config::default()).is_ok());
    }
}
