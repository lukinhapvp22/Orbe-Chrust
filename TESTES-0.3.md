# Orbe Chrust 0.3 • Testes em sites reais

**26 de dezembro de 2026 · Linux x86-64 · 1440 × 900**

O navegador ainda tem compatibilidade parcial. As 20 páginas públicas produziram 18 respostas HTTP 200 e duas HTTP 403. Uma das respostas 200 foi uma tela de verificação de conta. Em 13 páginas o mecanismo encontrou pelo menos uma ocorrência do termo procurado. Nove responderam à rolagem com mudança na posição vertical. Algumas páginas curtas cabem na janela inteira.

## O que foi testado

Cada tentativa abriu um perfil temporário no próprio aplicativo usando rede HTTPS, interpretação HTML, layout, pintura e controles reais. O teste executou Browser::frame e o renderizador Glow em superfície EGL fora da tela. Os eventos de mouse e teclado foram simulados. As capturas vieram diretamente do quadro produzido pelo aplicativo.

O teste aguardou os recursos críticos de layout por até 28 segundos e deu mais 3,6 segundos para atualização da página. O primeiro quadro foi salvo antes de testar scripts. A busca percorreu o texto do layout da página inteira. O teste mediu a posição logo após um evento de roda. A espera foi limitada, portanto funções muito lentas podem ter ficado de fora. Os dados refletem as respostas recebidas na rede de teste, com proxy e certificado de teste. O executável de distribuição não inclui esse certificado.

## Resultados por página

A coluna de busca mostra ocorrências do termo definido antes do teste. Uma ocorrência também pode estar em uma mensagem de erro. A coluna JS indica o resultado de solicitar a ativação do interpretador experimental em cada documento, depois de testar o layout. O aplicativo mantém scripts desativados por padrão e não tenta executá-los em páginas com política CSP. A contagem de erros é a do último evento do interpretador e pode incluir scripts não carregados.

| Página | HTTP | Busca | Rolou | JS | Resultado observado |
|---|---:|---|---|---|---|
| [Rust](https://rust-lang.org/) | 200 | Rust × 26 | Sim | 1 erro(s) | Página formatada. O link Learn abriu a página de aprendizado após redirecionamento. |
| [GitHub](https://github.com/rust-lang/rust) | 200 | Rust × 23 | Sim | Bloqueado por CSP | Repositório com texto pesquisável, ícones e navegação desalinhada. Estilos incompletos. |
| [Wikipédia](https://pt.wikipedia.org/wiki/Xadrez) | 200 | xadrez × 249 | Sim | Bloqueado por CSP | O artigo abriu. Busca, rolagem e digitação no campo funcionaram. Faltaram imagens. |
| [YouTube](https://www.youtube.com/) | 200 | YouTube × 0 | Sim | Bloqueado por CSP | Controles provisórios, sem feed utilizável nem elemento de vídeo na página inicial. |
| [Google Maps](https://www.google.com/maps) | 200 | Maps × 1 | Não | 1 erro(s) | Apareceu o aviso sobre JavaScript. O mapa não apareceu. |
| [Lichess](https://lichess.org/) | 200 | lichess × 12 | Sim | Bloqueado por CSP | Página inicial e link de análise abriram. Voltar funcionou. |
| [Playwright TodoMVC](https://demo.playwright.dev/todomvc/) | 403 | todos × 0 | Não | Sem script aceito | Acesso negado no ambiente. Inconclusivo. |
| [OpenStreetMap](https://www.openstreetmap.org/) | 200 | OpenStreetMap × 2 | Não | Bloqueado por CSP | Menus e mensagem sobre JavaScript, sem mapa interativo. |
| [MDN](https://developer.mozilla.org/en-US/docs/Web/JavaScript) | 200 | JavaScript × 45 | Sim | Bloqueado por CSP | Artigo, navegação lateral, pesquisa de texto e rolagem disponíveis. |
| [Google](https://www.google.com/) | 200 | Google × 3 | Não | 1 erro(s) | Campo aceitou xadrez e enviou a consulta. A página de destino pediu redirecionamento e não exibiu a lista de resultados. |
| [Hacker News](https://news.ycombinator.com/) | 200 | Hacker News × 1 | Sim | Bloqueado por CSP | Lista formatada. Clique em new e Voltar funcionaram. |
| [Selenium Web Form](https://www.selenium.dev/selenium/web/web-form.html) | 403 | Web form × 0 | Não | Sem script aceito | Acesso negado no ambiente. Inconclusivo. |
| [Chess.com](https://www.chess.com/) | 200 | chess × 9 | Sim | Bloqueado por CSP | Título, menu e botão inicial visíveis. Conteúdo incompleto. Partida não testada. |
| [Example.org](https://example.org/) | 200 | documentation × 1 | Não | 1 erro(s) | Texto explicativo visível e pesquisável. |
| [Análise do Lichess](https://lichess.org/analysis) | 200 | Análise × 1 | Não | Bloqueado por CSP | Tabuleiro vazio. Clicar em e2 e e4 não produziu lance. |
| [Calculadora Desmos](https://www.desmos.com/calculator) | 200 | Desmos × 0 | Não | 3 erro(s) | Só apareceu o logotipo, sem a calculadora. |
| [Mercado Livre](https://www.mercadolivre.com.br/) | 200 | Mercado Livre × 1 | Não | Bloqueado por CSP | Redirecionamento para verificação de conta. Catálogo não avaliado. |
| [Reddit](https://www.reddit.com/r/rust/) | 200 | rust × 0 | Sim | Bloqueado por CSP | Indicador central, sem a lista de publicações de r/rust. |
| [TodoMVC React](https://todomvc.com/examples/react/dist/) | 200 | todos × 0 | Não | 1 erro(s) | Apenas o rodapé apareceu. Nenhum campo para criar tarefas. |
| [Twitch](https://www.twitch.tv/) | 200 | Twitch × 0 | Não | 5 erro(s) | Carregamento permaneceu na tela, sem conteúdo reproduzível. |

## Interações verificadas em rodadas adicionais

- Na Wikipédia e no Google, cliques no campo e seis teclas produziram o valor `xadrez`. No Google, Enter iniciou uma requisição GET de busca. A resposta foi 200, com aviso de redirecionamento. Nenhum formulário de cadastro ou de compra foi enviado.
- No Hacker News, o aplicativo abriu `/newest` e voltou à página inicial. No Lichess, abriu `/analysis` e voltou ao início. No site Rust, o clique em Learn abriu `/learn/`.
- No tabuleiro local de análise do Lichess, os dois cliques em e2 e e4 não alteraram o quadro. As duas imagens foram idênticas e havia zero elementos de peça antes e depois. Não houve partida online.
- Na página inicial do YouTube, a tentativa de habilitar scripts foi recusada pelo navegador. Não havia elemento de vídeo no documento após a tentativa. No TodoMVC React, o interpretador acusou um erro e o número de campos continuou em zero.
- Veja a nova guia em [tabs.png](tests/capturas/tabs.png), o site do Rust em [showcase.png](tests/capturas/showcase.png) e o tabuleiro em [e4-move.png](tests/capturas/e4-move.png). Os demais nomes correspondem à primeira coluna de `tests/sites.tsv`. Os sufixos `-type` e `-js` indicam digitação e tentativa de executar scripts.

## Alcance

Os 98 testes do navegador e os 6 do processo auxiliar passaram em Linux. Os testes de aquisição são separados e um término sem falhas apenas indica que a medição terminou. As amostras não permitem calcular uma porcentagem de compatibilidade da web. Não houve comparação pixel a pixel com Chrome. Não foram validados logins, pagamentos, chamadas, DRM, extensões, reprodução de mídia, segurança de produção ou execução dos binários no Windows. Os scripts têm acesso limitado ao documento. Recursos vindos de outras origens são bloqueados. O projeto ainda não inclui um porte integral do Chromium.

## Como repetir em Linux

Use um perfil de teste sem contas. É preciso Rust, a biblioteca libEGL.so.1, Mesa com suporte a EGL sem janela e acesso à internet. Os comandos abaixo partem da raiz do pacote e usam os diretórios padrão do Cargo. Escolha um diretório de saída novo a cada rodada.

```sh
cargo build --locked --manifest-path script/Cargo.toml
export ORBE_TEST_WORKER="$PWD/script/target/debug/orbe-chrust-script"
export RUST_MIN_STACK=16777216 LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2
export CHRUST_DIR="$PWD/rodada-01"
cargo test --locked --features site-tests -- --ignored --exact live_sites::suite --nocapture
```

Por padrão o comando não solicita execução de scripts externos. Para repetir a tentativa de ativação feita neste relatório, defina `CHRUST_JS=1` no ambiente de teste isolado antes de iniciar a suíte. O controle de CSP continua ativo. A saída contém um registro e uma captura por endereço. Para repetir só a navegação do Hacker News ou a tentativa de lance, use os comandos abaixo.

```sh
CHRUST_URL=https://news.ycombinator.com/ CHRUST_LINK=https://news.ycombinator.com/newest CHRUST_OUT=hn-click cargo test --locked --features site-tests -- --ignored --exact live_sites::run --nocapture
CHRUST_URL=https://lichess.org/analysis CHRUST_CHESS=1 CHRUST_OUT=analise cargo test --locked --features site-tests -- --ignored --exact live_sites::run --nocapture
```

Os cliques de análise usam as posições observadas em 1440 × 900. Confira se o tabuleiro manteve o mesmo tamanho e posição antes de interpretar o resultado. Conteúdo, scripts, idioma, regras de acesso e respostas dos sites podem variar.
