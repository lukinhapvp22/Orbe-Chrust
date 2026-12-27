# Orbe Chrust 0.6

O navegador carrega módulos JavaScript externos sem importações quando o arquivo é da mesma origem e tem um tipo MIME JavaScript aceito. Há um limite conjunto de três arquivos clássicos ou módulos por página. A execução continua sujeita às restrições de CSP da versão anterior. O teste em loopback baixou o arquivo servido por HTTP e confirmou a alteração do título para 42 após await no nível superior.

| Teste em Linux | Resultado |
|---|---|
| Navegador | 107 testes internos passaram. |
| YouTube | HTTP 200. Nenhum player disponível. |
| Google Maps | HTTP 200. O interpretador registrou um erro e o mapa não abriu. |
| Análise do Lichess | HTTP 200. A página exibiu o tabuleiro sem peças. |

O pacote inclui binários para Windows x64. A execução no Windows ainda não foi verificada. Continuam pendentes as dependências de módulos, as APIs de navegador necessárias aos três sites e a validação da compatibilidade geral.
