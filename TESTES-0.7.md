# Orbe Chrust 0.7

O carregador em Rust encaminha importações ao processo do navegador. Isso preserva a política de mesma origem, a verificação do tipo de conteúdo JavaScript e a ausência de acesso a arquivos pelo interpretador. Os endereços relativos usam o endereço final do módulo que faz a importação. O interpretador reutiliza os módulos que já analisou. Há limite de 24 pedidos de dependência por documento e os limites de execução anteriores continuam ativos. Import maps, atributos de importação, módulos de outras origens e pacotes identificados por nome ainda estão fora do escopo implementado.

O teste em loopback serviu três arquivos separados, com importação relativa e reexportação entre diretórios. O navegador baixou os arquivos e o interpretador alterou o título para 42 após executar o módulo. Passaram 107 testes internos do navegador e 7 do interpretador em Linux. Os executáveis Windows x64 foram compilados em Linux. A execução nativa no Windows ainda precisa ser validada.

| Site | Resultado |
|---|---|
| YouTube | A página abriu sem player. A política do documento impediu a ativação experimental dos scripts. |
| Google Maps | Houve erro no interpretador e o mapa não apareceu. |
| Lichess, análise | O tabuleiro abriu sem peças e a tentativa de lance não alterou o estado. |

As APIs web necessárias aos três sites e a reprodução de mídia ainda estão pendentes. O código próprio permanece sob Apache 2.0.
