//! Cliente mínimo para /chat/completions de servidores locais, via HTTP/1.0 em TcpStream
//! (HTTP/1.0 evita resposta em chunks, então ler até o fechamento basta).

use crate::config::{split_url, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const SYSTEM: &str = "Você edita código. Para cada alteração, responda com o caminho do arquivo \
em uma linha e depois um bloco neste formato exato:\n\
<<<<<<< SEARCH\n(trecho existente, idêntico ao arquivo)\n=======\n(trecho novo)\n>>>>>>> REPLACE\n\
O trecho SEARCH deve aparecer exatamente uma vez no arquivo. Para criar um arquivo, deixe SEARCH vazio.";

pub fn build_request(c: &Config, user: &str) -> Value {
    json!({
        "model": c.model,
        "stream": false,
        "temperature": 0,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": user}
        ]
    })
}

pub fn extract_reply(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("resposta não é JSON: {e}"))?;
    if let Some(err) = v.get("error") {
        return Err(format!("o servidor devolveu erro: {err}"));
    }
    v["choices"][0]["message"]["content"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "resposta sem choices[0].message.content".to_string())
}

pub fn chat(c: &Config, user: &str) -> Result<String, String> {
    let (host, port, base_path) = split_url(&c.base_url)?;
    let path = format!("{base_path}/chat/completions");
    let payload = build_request(c, user).to_string();
    let mut req = format!(
        "POST {path} HTTP/1.0\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        payload.len()
    );
    if let Some(k) = &c.api_key {
        req.push_str(&format!("Authorization: Bearer {k}\r\n"));
    }
    req.push_str("\r\n");

    let timeout = Duration::from_secs(c.timeout_secs);
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("{host}:{port}: {e}"))?
        .next()
        .ok_or_else(|| format!("{host}:{port}: sem endereço"))?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| {
        format!("não consegui conectar em {host}:{port} ({e}). O servidor local está rodando?")
    })?;
    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(timeout)).ok();
    s.write_all(req.as_bytes()).and_then(|_| s.write_all(payload.as_bytes())).map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| format!("leitura: {e}"))?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("resposta HTTP malformada")?;
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200") {
        return Err(format!("HTTP: {status}\n{}", body.chars().take(300).collect::<String>()));
    }
    extract_reply(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrai_resposta() {
        let b = r#"{"choices":[{"message":{"role":"assistant","content":"oi"}}]}"#;
        assert_eq!(extract_reply(b).unwrap(), "oi");
        assert!(extract_reply(r#"{"error":{"message":"x"}}"#).is_err());
        assert!(extract_reply("{}").is_err());
        assert!(extract_reply("nao json").is_err());
    }

    #[test]
    fn corpo_da_requisicao() {
        let r = build_request(&Config::default(), "faça X");
        assert_eq!(r["messages"][1]["content"], "faça X");
        assert_eq!(r["stream"], false);
    }
}
