# Propriedades que valem ser verificadas formalmente

Se o protótipo for portado para uma linguagem com verificação (como a Rattle),
estas são as garantias que o código atual só testa por exemplo:

1. `safe_path`: para qualquer entrada, o resultado fica dentro de `root` (sem `..`, sem caminho absoluto).
2. `find_bytes` (Assembly): lê apenas dentro de `[0, hay_len)` e `[0, needle_len)`, e retorna o menor índice de ocorrência ou -1.
3. `apply_to_text`: se retorna Ok, o SEARCH ocorria exatamente uma vez no original.
4. `apply`: ou todas as edições são gravadas, ou nenhum arquivo muda (tudo-ou-nada).
