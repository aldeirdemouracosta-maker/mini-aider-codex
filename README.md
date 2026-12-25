# mini-aider-codex

Protótipo mínimo em **Rust** e **Assembly x86-64** que junta ideias do [Aider](https://github.com/aider-ai/aider) (edições `SEARCH/REPLACE`, repo map, commit automático) e do [Codex CLI](https://github.com/openai/codex) (só a ideia de confinar caminhos; não tem sandbox, execpolicy nem aprovações). Fala com LLMs locais: Ollama, LM Studio e llama.cpp.

> Estado: protótipo. Testado de verdade com Ollama e com o `llama-server` do llama.cpp, em modelos pequenos (qwen2.5-coder 1,5B e 7B) e pedidos simples. O LM Studio nunca foi testado.

## Uso

```bash
cargo build --release
B=target/release/mini-aider-codex

$B map .                                   # mapa de definições do repositório
$B apply --root . resposta.txt             # aplica blocos SEARCH/REPLACE e faz commit
$B apply --root . --dry-run resposta.txt   # só mostra o que editaria
$B chat --root . --file src/a.rs --apply "troque a saudação"   # pede ao LLM, aplica e commita
$B chat --no-stream "pedido"               # resposta inteira, sem streaming
$B chat --file src/a.rs --whole --apply "pedido"   # modo whole: o modelo devolve o arquivo inteiro
$B config --init                           # cria mini-aider.conf de exemplo
$B config                                  # mostra a configuração resolvida
```

Formato que o modelo deve responder:

```
src/a.rs
<<<<<<< SEARCH
    println!("ola");
=======
    println!("olá, mundo");
>>>>>>> REPLACE
```

### Modo `--whole`

No modo `SEARCH/REPLACE`, uma edição cujo REPLACE tem menos linhas que o SEARCH é recusada (o modelo pequeno às vezes apaga linhas vizinhas sem querer). `--allow-shrink` libera, em `chat` e em `apply`. A regra só conta linhas: um REPLACE com o mesmo número de linhas mas conteúdo errado passa, e mudanças que o modelo faz além do pedido continuam possíveis. Confira o resultado.

Se o modelo ignorar o formato e mandar um arquivo passado com `--file` inteiro, o programa lê a resposta como no `--whole` e mostra o diff. Com `--apply`, só grava depois de você responder `s` (sem terminal, vale "não"), e recusa arquivos que perderiam linhas (`--allow-shrink` libera).

Em servidor local (`allow_remote` desligado) cada pedido leva `"cache_prompt": false`. No `llama-server` isso fez pedidos idênticos darem respostas idênticas; antes, com o 1,5B, só a primeira de 6 saía correta. No Ollama não teve efeito nos testes, e no LM Studio não foi testado.

O repo map (`map` e o contexto de `chat`) deixa de fora o que o git ignora. Arquivos novos ainda sem commit e não ignorados continuam entrando. Fora de um repositório git, ou dentro de uma pasta que o git ignora, a pasta é percorrida inteira.

Modelos que não seguem `SEARCH/REPLACE` (o `qwen2.5-coder:7b` no Ollama, por exemplo) costumam devolver o arquivo inteiro. Com `--whole` o protótipo aceita isso: mostra o diff e, com `--apply`, grava e faz o commit. Exige `--file`, e só esses arquivos podem ser reescritos. Recusa respostas cortadas, arquivos que o modelo não recebeu e respostas que reduzem o arquivo a menos da metade das linhas (`--allow-shrink` libera). Sem `--apply`, só mostra o diff.

## Configuração

Arquivo `mini-aider.conf` (ou `~/.config/mini-aider/config`), com `chave = valor`:

```
provider = ollama     # ollama | lmstudio | llamacpp (ou "llama")
model = qwen2.5-coder
# base_url = http://127.0.0.1:11434/v1
# api_key = ...
timeout = 120
```

| provider | endereço padrão |
|---|---|
| `ollama` | `http://127.0.0.1:11434/v1` |
| `lmstudio` | `http://127.0.0.1:1234/v1` |
| `llamacpp` | `http://127.0.0.1:8080/v1` |

Variáveis `MINI_PROVIDER`, `MINI_BASE_URL`, `MINI_MODEL` e `MINI_API_KEY` têm prioridade sobre o arquivo. Só `http://` é aceito, e endereços fora do loopback são recusados, a menos que `allow_remote = true`.

## Testando com o LM Studio

O LM Studio nunca foi testado com o protótipo. Para testar (os nomes dos menus mudam entre versões):

1. No LM Studio, baixe e carregue um modelo de código pequeno (por exemplo um `qwen2.5-coder`) e inicie o servidor local (aba **Developer**, **Start Server**; porta padrão 1234). Pela CLI: `lms server start`.
2. Confira que responde e anote o `id` do modelo: `curl http://127.0.0.1:1234/v1/models`.
3. Num repositório git de teste, crie o `mini-aider.conf` com esse `id`:

```
provider = lmstudio
model = ID-DO-MODELO
timeout = 300
```

4. Rode primeiro o modo `--whole`, que foi o mais confiável nos testes com outros servidores. Sem `--apply`, só mostra o diff:

```bash
mini-aider-codex chat --file a.rs --whole "troque a mensagem impressa para: oi mundo"
```

5. Se o diff estiver certo, repita com `--apply`. Depois teste o modo padrão (`SEARCH/REPLACE`) e o `--no-stream`.

Se der "não consegui conectar", o servidor local está desligado ou em outra porta; acrescente `base_url = http://127.0.0.1:PORTA/v1`. Se der erro de modelo, o `model` difere do `id` do passo 2. Resultados e erros são bem-vindos nas issues.

## Segurança

- Caminhos absolutos ou com `..` são recusados.
- O trecho `SEARCH` precisa existir **uma única vez** no arquivo.
- Tudo ou nada: se uma edição falha, nenhum arquivo é alterado.
- O código do repositório só é enviado a servidores em loopback por padrão.

## Testes

```bash
cargo test
```

Nos testes com o Ollama, o `qwen2.5-coder:1.5b` segue `SEARCH/REPLACE` em pedidos simples e o 7B só funcionou com `--whole`.

A busca de substring é uma rotina em Assembly (SSE2) em Linux x86-64. Nos demais sistemas entra uma versão em Rust puro. O CI roda em Ubuntu x86-64, Ubuntu ARM e Windows; o macOS não é testado.

Propriedades que valeria verificar formalmente: [`PROPRIEDADES.md`](PROPRIEDADES.md).
