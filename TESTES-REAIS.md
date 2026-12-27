# Orbe Chrust 0.4 • 27 de dezembro de 2026

Testes no Linux com o aplicativo fora da tela, novos perfis e scripts externos desligados. O número de ocorrências mede texto pesquisável no layout. Não comprova que um site inteiro funciona. Os executáveis Windows não foram executados. O programa principal foi compilado diretamente com rustc e bibliotecas da compilação anterior, o auxiliar é o mesmo da versão 0.3.

A Wikipédia exibiu fotos em português e árabe. No GitHub houve falha de layout e nova tentativa simplificada. O Google continuou sem resultados úteis nesta rede. A renderização de japonês apresentou avisos de segmentação de texto. Não foi demonstrado suporte integral a scripts, vídeo, mapas ou jogos.

| Endereço | HTTP | Busca | Ocorrências |
|---|---|---|---:|
| https://html.duckduckgo.com/html/?q=xadrez | 200 | xadrez | 31 |
| https://www.bing.com/search?q=xadrez | 200 | xadrez | 26 |
| https://www.google.com/search?q=xadrez | 200 | xadrez | 0 |
| https://pt.wikipedia.org/w/index.php?search=xadrez | 200 | xadrez | 249 |
| https://jvns.ca/ | 200 | Julia | 8 |
| https://simonwillison.net/ | 200 | Simon | 2 |
| https://www.aozora.gr.jp/ | 200 | 青空 | 26 |
| https://www.w3.org/International/questions/qa-html-encoding-declarations.es | 200 | HTML | 38 |
| https://www.heise.de/ | 200 | heise | 84 |
| https://ar.wikipedia.org/wiki/شطرنج | 200 | شطرنج | 200 |
| https://rust-lang.org/ | 200 | Rust | 26 |
| https://github.com/rust-lang/rust | 200 | Rust | 23 |
| https://pt.wikipedia.org/wiki/Xadrez | 200 | xadrez | 249 |
| https://lichess.org/ | 200 | lichess | 10 |

As capturas desta versão têm prefixo v04-. Para repetir a rodada, use tests/internacional.tsv no lugar de tests/sites.tsv antes da compilação seguindo TESTES-0.3.md.