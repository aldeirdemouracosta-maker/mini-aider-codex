//! Cliente mínimo para /chat/completions de servidores locais, via HTTP/1.0 em TcpStream
//! (HTTP/1.0 evita resposta em chunks, então ler até o fechamento basta).

use crate::config::{split_url, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const SYSTEM: &str = "Você edita código. Responda SOMENTE com blocos de edição, sem explicações e sem cercas de código (```).\n\
Cada bloco tem o caminho do arquivo em uma linha, depois o bloco exatamente neste formato:\n\
<<<<<<< SEARCH\n(trecho existente, idêntico ao arquivo)\n=======\n(trecho novo)\n>>>>>>> REPLACE\n\
O trecho SEARCH deve aparecer exatamente uma vez no arquivo. Para criar um arquivo, deixe SEARCH vazio.\n\
\n\
Exemplo. Pedido: troque 2 por 3 em soma.rs\n\
Resposta:\n\
soma.rs\n\
<<<<<<< SEARCH\n\
    let n = 2;\n\
=======\n\
    let n = 3;\n\
>>>>>>> REPLACE";

pub fn build_request(c: &Config, system: &str, user: &str) -> Value {
    let mut body = json!({
        "model": c.model,
        "stream": false,
        "temperature": 0,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ]
    });
    // Com o cache de prompt, o llama-server respondeu diferente a pedidos idênticos.
    // Só em servidor local: uma API remota pode rejeitar um campo que não conhece.
    if !c.allow_remote {
        body["cache_prompt"] = Value::Bool(false);
    }
    body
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

/// Lê um corpo `Transfer-Encoding: chunked` como um fluxo contínuo de bytes.
pub struct Chunked<R: BufRead> {
    inner: R,
    remaining: usize,
    need_crlf: bool,
    done: bool,
}

impl<R: BufRead> Chunked<R> {
    pub fn new(inner: R) -> Self {
        Chunked {
            inner,
            remaining: 0,
            need_crlf: false,
            done: false,
        }
    }
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut line = String::new();
            if self.need_crlf {
                self.inner.read_line(&mut line)?; // CRLF depois dos dados do pedaço anterior
                line.clear();
            }
            if self.inner.read_line(&mut line)? == 0 {
                self.done = true;
                return Ok(0);
            }
            let size = line.trim().split(';').next().unwrap_or("");
            self.remaining = usize::from_str_radix(size, 16).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "tamanho de chunk inválido")
            })?;
            if self.remaining == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let want = buf.len().min(self.remaining);
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 {
            self.done = true;
            return Ok(0);
        }
        self.remaining -= n;
        self.need_crlf = self.remaining == 0;
        Ok(n)
    }
}

/// Consome eventos SSE (`data: {...}`), chamando `on_token` a cada pedaço de texto.
/// Se o servidor ignorar `stream` e devolver um JSON comum, trata isso também.
pub fn parse_sse<R: BufRead>(mut r: R, on_token: &mut dyn FnMut(&str)) -> Result<String, String> {
    let mut full = String::new();
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        if r.read_line(&mut line)
            .map_err(|e| format!("leitura: {e}"))?
            == 0
        {
            break;
        }
        let t = line.trim();
        if t.is_empty() || t.starts_with(':') {
            continue; // separador de eventos ou comentário keep-alive
        }
        if first && t.starts_with('{') {
            let mut rest = t.to_string();
            r.read_to_string(&mut rest)
                .map_err(|e| format!("leitura: {e}"))?;
            let reply = extract_reply(&rest)?;
            on_token(&reply);
            return Ok(reply);
        }
        first = false;
        let Some(data) = t.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let v: Value =
            serde_json::from_str(data).map_err(|e| format!("evento SSE inválido: {e}"))?;
        if let Some(err) = v.get("error") {
            return Err(format!("o servidor devolveu erro: {err}"));
        }
        if let Some(piece) = v["choices"][0]["delta"]["content"].as_str() {
            if !piece.is_empty() {
                on_token(piece);
                full.push_str(piece);
            }
        }
    }
    Ok(full)
}

fn open(
    c: &Config,
    system: &str,
    user: &str,
    stream: bool,
) -> Result<(String, BufReader<TcpStream>), String> {
    let (host, port, base_path) = split_url(&c.base_url)?;
    let path = format!("{base_path}/chat/completions");
    let mut body = build_request(c, system, user);
    body["stream"] = Value::Bool(stream);
    let payload = body.to_string();
    let mut req = format!(
        "POST {path} HTTP/1.0\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        payload.len()
    );
    if stream {
        req.push_str("Accept: text/event-stream\r\n");
    }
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
    s.write_all(req.as_bytes())
        .and_then(|_| s.write_all(payload.as_bytes()))
        .map_err(|e| e.to_string())?;

    let mut r = BufReader::new(s);
    let mut head = String::new();
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).map_err(|e| format!("leitura: {e}"))? == 0 {
            break;
        }
        if l == "\r\n" || l == "\n" {
            break;
        }
        head.push_str(&l);
    }
    let status = head.lines().next().unwrap_or("").to_string();
    if !status.contains(" 200") {
        let mut rest = String::new();
        let _ = r.read_to_string(&mut rest);
        return Err(format!(
            "HTTP: {status}\n{}",
            rest.chars().take(300).collect::<String>()
        ));
    }
    Ok((head, r))
}

/// Resposta completa de uma vez (sem streaming).
pub fn chat(c: &Config, system: &str, user: &str) -> Result<String, String> {
    let (head, mut r) = open(c, system, user, false)?;
    let mut body = String::new();
    if head.to_lowercase().contains("transfer-encoding: chunked") {
        Chunked::new(r).read_to_string(&mut body)
    } else {
        r.read_to_string(&mut body)
    }
    .map_err(|e| format!("leitura: {e}"))?;
    extract_reply(&body)
}

/// Resposta em streaming: `on_token` recebe cada pedaço assim que chega.
pub fn chat_stream(
    c: &Config,
    system: &str,
    user: &str,
    on_token: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let (head, r) = open(c, system, user, true)?;
    if head.to_lowercase().contains("transfer-encoding: chunked") {
        parse_sse(BufReader::new(Chunked::new(r)), on_token)
    } else {
        parse_sse(r, on_token)
    }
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
    fn sse_junta_pedacos() {
        let sse = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
                   : keep-alive\n\n\
                   data: {\"choices\":[{\"delta\":{\"content\":\"ol\"}}]}\n\n\
                   data: {\"choices\":[{\"delta\":{\"content\":\"á\"}}]}\n\n\
                   data: [DONE]\n\n";
        let mut got = Vec::new();
        let full = parse_sse(std::io::Cursor::new(sse), &mut |p| got.push(p.to_string())).unwrap();
        assert_eq!(full, "olá");
        assert_eq!(got, vec!["ol", "á"]);
    }

    #[test]
    fn sse_erro_e_json_comum() {
        let e = parse_sse(
            std::io::Cursor::new("data: {\"error\":{\"message\":\"x\"}}\n"),
            &mut |_| {},
        );
        assert!(e.is_err());
        let ok = r#"{"choices":[{"message":{"content":"inteira"}}]}"#;
        assert_eq!(
            parse_sse(std::io::Cursor::new(ok), &mut |_| {}).unwrap(),
            "inteira"
        );
        assert!(parse_sse(std::io::Cursor::new("data: {quebrado\n"), &mut |_| {}).is_err());
    }

    #[test]
    fn chunked_decodifica() {
        let raw = "5\r\nhello\r\n7\r\n, mundo\r\n0\r\n\r\n";
        let mut out = String::new();
        Chunked::new(std::io::Cursor::new(raw))
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "hello, mundo");
        // evento SSE cortado no meio entre dois chunks continua inteiro
        let raw =
            "9\r\ndata: {\"c\r\n25\r\nhoices\":[{\"delta\":{\"content\":\"x\"}}]}\n\r\n0\r\n\r\n";
        let full = parse_sse(
            BufReader::new(Chunked::new(std::io::Cursor::new(raw))),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(full, "x");
    }

    #[test]
    fn corpo_da_requisicao() {
        let r = build_request(&Config::default(), SYSTEM, "faça X");
        assert_eq!(r["messages"][1]["content"], "faça X");
        assert_eq!(r["stream"], false);
        assert_eq!(r["cache_prompt"], false);
        let remoto = Config {
            allow_remote: true,
            ..Config::default()
        };
        assert!(build_request(&remoto, SYSTEM, "x")
            .get("cache_prompt")
            .is_none());
    }
}
