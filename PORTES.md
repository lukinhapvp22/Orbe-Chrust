# Portes do Chromium

O código principal do Orbe Chrust é independente. O projeto reutiliza algoritmos específicos do Chromium, reimplementados em Rust. O Chromium não é compilado nem incorporado no executável. Os termos de redistribuição dos trechos adaptados estão em LICENSE-Chromium.

| Fonte original | Implementação local | Escopo |
| --- | --- | --- |
| [url/url_canon_path.cc](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_path.cc) | src/chromium.rs | Caminhos em bytes para URLs HTTP e HTTPS, segmentos de ponto, barras, escapes e preservação de pontos codificados dentro de nomes |
| [base/strings/escape.cc](https://chromium.googlesource.com/chromium/src/+/main/base/strings/escape.cc) | src/chromium.rs | Codificação de parâmetros de busca e escape de texto para exibição em HTML |
| [net/base/mime_sniffer.cc](https://chromium.googlesource.com/chromium/src/+/main/net/base/mime_sniffer.cc) | src/mime.rs | Reconhecimento inicial de HTML, XML, assinaturas de arquivos e bytes binários quando falta um tipo definido |
| [url/url_canon_unittest.cc](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_unittest.cc) | src/chromium_cases.rs | 45 casos da modalidade de bytes, incluindo NUL e barras invertidas |
| [net/base/mime_sniffer_unittest.cc](https://chromium.googlesource.com/chromium/src/+/main/net/base/mime_sniffer_unittest.cc) | src/mime.rs | Classificação dos 256 valores de byte e amostras de assinaturas |
| [url/url_canon_query.cc](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_query.cc) e [url/url_canon_internal.h](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_internal.h) | src/chromium.rs | Codificação de consultas em UTF-8 |
| [url/url_canon_etc.cc](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_etc.cc) | src/chromium.rs | Codificação do fragmento, preservando o delimitador quando o fragmento é vazio |
| [net/http/http_util.cc](https://chromium.googlesource.com/chromium/src/+/main/net/http/http_util.cc) e [net/http/http_byte_range.cc](https://chromium.googlesource.com/chromium/src/+/main/net/http/http_byte_range.cc) | src/http_port.rs | Validação de tokens e valores, leitura de intervalos e limites de bytes. O carregador envia e entrega uma única faixa por pedido |
| [net/base/data_url.cc](https://chromium.googlesource.com/chromium/src/+/main/net/base/data_url.cc) | src/http_port.rs | Tipo básico, decodificação de percentuais e Base64 de subrecursos data. Sem reserialização de parâmetros |
| [url/url_canon_unittest.cc](https://chromium.googlesource.com/chromium/src/+/main/url/url_canon_unittest.cc) | src/suffix_cases.rs | 22 casos de consulta e fragmento |

## Escopo do inventário

INVENTARIO.csv lista 1410 caminhos encontrados na raiz e em 24 listagens adicionais do repositório oficial do Chromium. Foram consultadas as pastas de componentes, navegador, partes do Blink, rede, interface, mídia e outras áreas. A lista contém pastas de documentação e testes e referências a outros repositórios. Não é um inventário recursivo completo de módulos ou alvos de compilação. Os objetos Git de cada consulta à branch main estão identificados. Uma branch pode mudar entre consultas.

A marca “Parcial” identifica código adaptado em algum ponto daquela árvore. “Sem porte” significa que não foi portado código daquele caminho. Nenhuma dessas árvores foi portada integralmente. Substitutos em Rust não contam como portes do Chromium. Não use o número de linhas da planilha para estimar um percentual de compatibilidade.

## Comparação de caminhos

O arquivo tests/chromium-paths.json registra 1.000 entradas e os valores de pathname obtidos com Chromium Headless 156.0.8078.79. Para cada entrada, o navegador de referência recebeu uma URL formada por https://example.org e o caminho gerado. A comparação foi feita localmente, sem requisitar esses endereços. O corpus combina barras, sequências de pontos, escapes incompletos, símbolos, controles e Unicode. A implementação special_path produziu os mesmos 1.000 resultados nesse corpus. Execute o teste com o comando abaixo.

    cargo test --locked compare_chromium

O teste mede apenas esse componente. Não cobre toda a análise de URL, a navegação, a renderização ou o funcionamento de sites. A biblioteca url ainda faz a validação do endereço completo. O detector de formato é parcial e não tenta reproduzir todas as decisões de sniffing do Chrome.

O conjunto tests/chromium-query-fragment.json acrescenta 1.000 casos de consulta e fragmento comparados com a propriedade href do Chromium Headless 156.0.8078.79. O teste compara a rotina portada e a etapa seguinte de validação com o mesmo resultado de referência. As entradas incluem os caracteres ASCII imprimíveis e combinações de Unicode, escapes e delimitadores. O teste chromium_query_and_ref reproduz a comparação sem internet.

## Componentes independentes

O interpretador Boa e o motor wasmi são bibliotecas em Rust. O processo orbe-chrust-script recebe uma representação limitada do documento e devolve mudanças. O sistema não implementa todo o DOM, as APIs web nem o V8. O controle de memória via Job Object do Windows e o encerramento por tempo excedido não equivalem à sandbox do Chromium. A renderização da página continua no processo do aplicativo.

## Compatibilidade parcial de scripts

A ponte transmite uma parte da árvore, seus atributos, valores de campos e estados marcados ao processo de scripts. Algumas propriedades refletem seus atributos, incluindo `title`, `lang`, `name`, `type`, `placeholder` e `htmlFor` nos elementos suportados; `input.type` e `button.type` usam os padrões HTML e normalizam valores inválidos. Em inputs, `value` mantém o valor atual separado de `defaultValue` (atributo `value`); mudanças no atributo atualizam o valor enquanto o controle não foi editado por script. Valores de inputs `number`, data e hora inválidos são esvaziados; `color` normaliza cores hexadecimais ou volta a preto, `email` e `url` removem quebras de linha e `range` restringe atribuições aos limites configurados. `getAttributeNames()` e `hasAttributes()` consultam os atributos disponíveis nessa representação, e `dataset` oferece leitura, escrita, remoção e enumeração básicas de atributos `data-*`. `URL` e `URLSearchParams` oferecem operações comuns e sincronizam os parâmetros de objetos `URL`, com limites de tamanho; setters e navegação continuam parciais. O subconjunto de seletores inclui combinações simples, descendentes, filhos, irmãos e operadores básicos de atributos. `getElementsByName` consulta a representação disponível; os resultados das consultas oferecem `item()` e as coleções por classe ou tag também oferecem `namedItem()`. Há suporte parcial a ouvintes, captura e propagação, eventos de carregamento, entrada e envio, além de alterações de atributos, valores em campos de texto e estados marcados. Campos de texto editados pelo usuário enviam `change` ao perder o foco se o valor mudou; entradas de linha única também o enviam ao confirmar com Enter. Um clique direto que altera o estado de uma caixa de seleção envia `input` e `change` após `click` quando este não é cancelado. A navegação normal por links e o envio de formulários aguardam os respectivos callbacks antes da ação padrão.

Essas funcionalidades não representam um DOM completo: a árvore transmitida tem limites, suas relações não acompanham todas as alterações estruturais e a sintaxe de seletores é parcial. As coleções por classe, tag e nome acompanham alterações de atributos na árvore disponível, mas não acompanham alterações estruturais que não chegam à representação do processo de scripts. A execução e o carregamento de scripts, a validação de formulários e o cancelamento de outras ações padrão também diferem do Chromium. Em particular, links para fragmentos da mesma página não estão cobertos pelo cancelamento de navegação implementado. A restauração de caixas de seleção e de grupos de rádio conhecidos após clique direto cancelado depende da resposta assíncrona do processo de scripts; cliques sobrepostos e mudanças no grupo durante o evento ainda não estão completamente implementados. As bibliotecas e as APIs ainda não demonstram compatibilidade com todos os sites.

O carregador reconhece os tipos MIME JavaScript legados e ignora scripts clássicos marcados com `nomodule`. As restrições de origem, quantidade e políticas de conteúdo continuam em vigor.

`classList` oferece operações básicas, valor, tamanho, acesso por índice e iteração sobre os tokens disponíveis. A implementação do DOM continua parcial.

Scripts podem criar `Event`, `CustomEvent` e `EventTarget`, usar `dispatchEvent` nos alvos disponíveis e remover ouvintes pelo sinal de um `AbortController`. Há suporte básico a captura, propagação e cancelamento, além de `DOMException`, `AbortSignal.any()` e `AbortSignal.timeout()`. `setTimeout`, `setInterval` e seus canceladores aceitam callbacks. Há limites de quantidade e atraso mínimo; callbacks em forma de texto não são aceitos. A representação da árvore e as ações padrão para eventos sintéticos continuam parciais.

`requestAnimationFrame()` e `cancelAnimationFrame()` oferecem agendamento básico em intervalos de aproximadamente 16 ms. Callbacks pendentes do mesmo quadro recebem o mesmo timestamp; chamadas feitas durante um callback são agendadas para o quadro seguinte. O ritmo não acompanha a tela nem a visibilidade da aba, e não há integração com o ciclo de pintura do renderizador.

`performance.now()` usa relógio monotônico e `performance.timeOrigin` fornece uma origem em milissegundos desde Unix Epoch. Entradas de performance, observadores e a precisão configurada pelo navegador ainda não estão implementados.

`TextEncoder` e `TextDecoder` suportam UTF-8, `encodeInto`, decodificação com rótulos de `encoding_rs`, fatalidade, visualizações de bytes e tratamento básico de BOM. A conversão de todos os tipos de `BufferSource` e detalhes de todos os rótulos e estados ainda precisam de cobertura maior; o worker limita as operações a 2 MiB.

`queueMicrotask()` usa a fila de trabalhos do interpretador junto com promessas; erros são contabilizados, mas o tratamento completo de erros globais ainda não está implementado.

`document.forms`, `form.elements`, `form.length` e a propriedade `form` dos controles suportados acompanham associações por ancestralidade e pelo atributo `form` dentro da árvore disponível. Para nomes duplicados, a coleção oferece uma `RadioNodeList` básica com leitura e seleção de valor. Atribuir `checked` a um rádio também desmarca os demais rádios do grupo conhecido. A implementação não inclui elementos omitidos da representação do documento e não cobre todas as regras de grupos de rádio.

`FormData` oferece construção a partir de um formulário, seleção básica de controles bem-sucedidos, submitter explícito e operações de entrada com valores convertidos para texto (`append`, `set`, `get`, `getAll`, `has`, `delete`, iteradores e `forEach`). Checkboxes e rádios sem atributo `value` usam o valor padrão `on`. Arquivos, valores `Blob`, múltiplas opções selecionadas e serialização multipart ainda não estão implementados.

Os controles `input`, `select`, `textarea` e `button` expõem `willValidate`, `validity`, `validationMessage`, `setCustomValidity()`, `checkValidity()` e `reportValidity()`. Há validação básica de `required` para campos, caixas de seleção e grupos de rádio, erros personalizados, tipos email/URL, comprimentos, limites numéricos e padrões regex ancorados. A validação de email ignora espaços ASCII nas extremidades. `type=date` verifica formato, calendário, limites e step em dias; `type=time` verifica horário, limites e step em segundos; `type=month` verifica meses; `type=week` verifica semanas ISO, incluindo anos com 53 semanas; e `type=datetime-local` verifica data e horário locais. Esses tipos aplicam limites e step. `type=range` inicia no ponto médio dos limites, arredondado pelo step, considera os limites padrão de 0 a 100 e restringe valores numéricos ao intervalo durante a validação. `type=color` usa `#000000` como valor inicial quando não há outro valor. `willValidate` considera fieldsets desabilitados ancestrais e a exceção do primeiro `legend`, além de ignorar controles somente leitura conforme o tipo. Padrões usam o modo Unicode do interpretador, não cobrem todas as construções do modo `v`, e a verificação é ignorada acima de 1.024 bytes de padrão ou 65.536 bytes de valor. Outros detalhes dos tipos numéricos especiais e a interface visual de `reportValidity()` ainda não estão completos.

A submissão interceptada pelo worker bloqueia formulários inválidos antes do evento `submit`; `noValidate` e `formNoValidate` ignoram essa validação. `requestSubmit()` aplica a validação, aceita um submitter associado do tipo correto e dispara um evento `submit` cancelável. Cliques em botões e inputs `type=submit` usam esse caminho. `submit()` ignora a validação e não dispara o evento `submit`, conforme o método nativo. Os submitters expõem `formAction`, `formMethod`, `formEnctype`, `formTarget` e `formNoValidate`; action, method e enctype sobrescritos são aplicados ao envio, e `_blank` abre a submissão em nova aba. Quando a submissão não é cancelada, o worker passa formulário e submitter ao fluxo nativo de navegação do host. A construção de campos ainda herda as limitações descritas em `FormData`. `form.reset()` dispara um evento `reset` que pode cancelar a restauração; quando não cancelado, restaura valores e estados marcados dos inputs e o texto padrão de textareas, incluindo controles associados pelo atributo `form`. Cliques em botões e inputs `type=reset` executam essa ação após um `click` não cancelado.

## Identificação dos arquivos de referência

Os arquivos foram obtidos do espelho chromium/chromium, branch main. Os hashes SHA-256 identificam as cópias usadas para o porte mesmo quando a branch mudar.

- `url_canon_path.cc` — `0ecf3a23783686705e32d7737d6f19a8bb99721363b3df383fa6fc6d1213c99c`
- `url_canon_unittest.cc` — `99454f62896d7ecd44a0a8dd332f1061156ba3063c5f000b404fd0dd607d5dc6`
- `escape.cc` — `ab077ce9fd86b75770388e97830a8e92a3f127ac4d527d3dee0fee247ed132fe`
- `mime_sniffer.cc` — `ad8d1da38fad8b50f42359ff7a5eadb33ea63a9d2937fb1c8c4a76dae6814ec0`
- `mime_sniffer.h` — `6a84408cfc0deb20ce69920bf2a2d030eae87a0f4a551c4738fc4321afc8eb4f`
- `mime_sniffer_unittest.cc` — `c415feee59026b63c9bc6f8ef0f28ddfa3d6382c1bf99cc2146b2c8c51e078f6`
- `url_canon_query.cc` — `c6d30cd1d2d8bfd13d758430d043788ab62a25f9bcd234c94822cecadfd24b1c`
- `url_canon_internal.h` — `f05df92d7e60500e6fe43c91d1d404e689d332a6dfb6e73010683248c49e11f7`
- `url_canon_etc.cc` — `d28d1639b4fecbfc4548cc2b1b63ebd49ea75d1e49c40fe029e0f7fb4bff2966`
- `data_url.cc` — `7fb132a3692a4557dfe8d37347504b5eb77dfd385a48b526f1c18ce776c7781b`
- `data_url_unittest.cc` — `66202badccd28f4684513b3c7be79c5936e15e43b57e1821202556a4528faffc`
- `http_util.cc` — `a229dc1b80c334eb041f99cb76bb75df9b9f231af49455b0b0aa8c0b3ad371f5`
- `http_util_unittest.cc` — `255ca355dd119b49276dfa6db59b1d97342bceb457a51d051e0ce0953e06b001`
- `http_byte_range.cc` — `fb71d1f4ce07b966f3ae51a47720a26a2d19dde4bbf373c4b6ec48a2f9b070dc`
- `http_byte_range_unittest.cc` — `8712c396cafcce00a9b395f47959833bdcefb2d900f301fb06514b4f12c7fa32`
