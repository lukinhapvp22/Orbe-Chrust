# Orbe Chrust 0.8

O interpretador em Rust implementa parte de DOMTokenList para elementos existentes. Os métodos disponíveis são contains, add, remove, toggle, replace e item. A alteração de uma classe atualiza className, participa da seleção por classe e segue pelo canal existente de atualizações do navegador. Um teste confirma essas operações e verifica que uma chamada com um token inválido não aplica mudanças parciais.

A suíte em Linux incluiu 107 testes do navegador e oito do interpretador. O pacote contém executáveis compilados para Windows x64. A execução nativa no Windows ainda precisa ser verificada.

O código próprio permanece sob Apache 2.0.

| Site | Resultado da nova rodada |
|---|---|
| YouTube | HTTP 200. A página abriu sem player e o modo de scripts foi recusado pela política do documento. |
| Google Maps | HTTP 200. O interpretador registrou um erro e o mapa não abriu. |
| Lichess, análise | HTTP 200. A tentativa de lance manteve o tabuleiro sem peças. |

O suporte à reprodução de vídeo e as demais APIs necessárias a esses fluxos continuam pendentes. As capturas e resultados internos estão em tests/0.8.
