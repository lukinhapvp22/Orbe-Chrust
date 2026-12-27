# Orbe Chrust 0.5

Os testes rodaram em Linux no próprio navegador, com o interpretador da versão 0.5. O pacote contém executáveis para Windows x64. A execução no Windows ainda não foi verificada.

| Caso | Resultado |
|---|---|
| Módulo JavaScript embutido | Um módulo com exportação e await no nível superior atualizou o título do documento. |
| YouTube | HTTP 200. O modo de scripts foi recusado pela política do documento e nenhum elemento de vídeo apareceu. |
| Google Maps | HTTP 200. O navegador registrou um erro no modo de scripts e o mapa não abriu. |
| Lichess, análise | HTTP 200. O tabuleiro apareceu sem peças. A tentativa de lance manteve zero peças. A política de conteúdo bloqueou o modo de scripts. |

Passaram 106 testes internos do navegador e 7 do interpretador. Os testes de sites registraram as falhas acima. As capturas estão em tests/0.5.

O interpretador executa módulos embutidos sem importações. A compatibilidade com módulos externos, APIs completas do navegador, reprodução de vídeo, mapas e jogos continua pendente.
