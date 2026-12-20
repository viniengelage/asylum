# Planos de implementação (design → código)

Cada arquivo aqui é **um** item desenhado no `design/asylum/openpencil/Asylum.fig`, pronto para virar
código. A ideia é atacar um de cada vez, na ordem abaixo, e marcar o status aqui quando terminar.

| # | Plano | Boards | Tamanho | Depende de | Status |
|---|---|---|---|---|---|
| 1 | [Servidores MCP vira atalho](01-mcp-menu-atalho.md) | 19 · Projetos | P | — | fase 1 (63060b2c59) e fase 2 (e3b506854d) feitas; não validado no app |
| 2 | [Contexto da thread](02-contexto-da-thread.md) | 14 · Notas | M | — | fases 1–3 feitas (a4857e2d82, f1985fa07d, 9df4696992, 5e6745f4aa); não validado no app |
| 3 | [Projetos](03-projetos.md) | 19 · Projetos | G | — | fase 0 feita; fases 1, 2 e 4 parciais (713e0049dd, cd9c3bccca, 1a0b869649); fase 3 coberta pelo plano 04 (contas no perfil); ver pendências no plano |
| 4 | [Lançamentos (ASC + Play + EAS)](04-lancamentos.md) | 18 · Lançamentos | G | 3 (fase 3) para contas por projeto | fases 1–4 feitas (37a61a936f…34247ad9cb), só testadas com fixtures; contas no perfil até o 03 fase 3 |
| 5 | [Executar e depurar (tasks + debugger)](05-executar-e-depurar.md) | 20 · Executar e depurar | G | — (fase 0 é independente e pequena) | fases 0–4 feitas (2c9f9d0770, 09f23ec86d, 2031b17745…a652c7c70e); não validado no app |
| 6 | [Imagens nas notas](06-imagens-nas-notas.md) | 14 · Notas | M | — (combina com 02, que também mexe em notas) | fases 1–4 feitas em boa parte (aad1535a6a, dd17b31b15, 5e6745f4aa); pendências no plano |
| 7 | [Build limpa a partir de uma branch (EAS)](07-build-limpa-por-branch.md) | 18 · Lançamentos | M | 05 (fase 2) e 04 (fase 1) | fases 1–3 feitas (7624225b8b e seguinte); tool do agente no plano 10 |
| 8 | [CloudWatch (Insights + Live tail + Agent)](08-cloudwatch.md) | 10 · CloudWatch | G | — | fases 0–4 feitas (878cb4afb9 e seguinte); compila, clippy e testes ok; não validado no app nem contra a conta AWS |
| 9 | [Cenas (layouts nomeados, colunas e linhas)](09-cenas.md) | 21 · Cenas | G | — (base `unified_panes` já existe) | fases 0 e 1 feitas (revisão da base de slots incluída); fases 2–4 pendentes; não validado no app |
| 10 | [Lançar do build à loja, pela dock e pelo agente](10-lancar-pelo-agente.md) | 18 · Lançamentos (sem board novo) | G | 04 e 07 | fases 1–4 feitas, só fixtures; fase 0 (contas reais) pendente no app |
| 11 | [Servidores MCP: lista, detalhe e adicionar](11-mcp-servidores.md) | 23 · MCP | M | — | feito; não validado no app |
| 12 | [Correções: cenas e login da dock de API](12-correcoes-cenas-e-login-api.md) | 21 · Cenas (sem board novo) | M | 09 | feito em 2026-11-27 (menos D4–D6); não validado no app |
| 13 | [Agentes autônomos (rotinas)](13-agentes-autonomos.md) | 24 · Agentes autônomos | G | — | fases 0–4 feitas (963038aaf0, 3fe84e98d7, 3d23e0655c, 3e09b6d9c3 e o commit da fase 4); não validado no app; menção (@agente em PR) fica para depois |
| 14 | [Plataforma: Central × Código](14-plataforma-central.md) | 25 · Plataforma + componentes nas páginas 00 | G | 13 | ícones do estilo A no código; fases 0 e 1 feitas (sem commit; clippy e testes do modo ok; não validado no app); fase 2 (Hoje) feita sem commit, com as correções da revisão (Concluído hoje só com sucesso, descarte/parada marcados como `ended_by_user` e fora de "Com erro", título "Tudo em dia." sem saudação): clippy ok, 5 testes novos passando, não validada no app; pendente: estado de CI dos projetos, limite diário de tokens global, Mode Switch com a dock esquerda fechada, links internos de Agentes/Rotinas trocando a página da Central; lacunas do Hoje por falta de dado: "passo X de Y" e detalhe ao vivo da execução (progresso estimado pela duração média), aprovação em um clique (Aprovar/Postar revisão abrem a thread), diff real em "Ver o que mudou", motivo da pausa, nome da rotina (usa a 1ª linha do prompt), nome do modelo (usa o id), severidade do pedido, erro de provedor distinto de falha; fase 3 feita sem commit (composer do Hoje com `@agente` e chip de projeto, página do agente com abas Atividade / Instruções / Quando rodar / Ferramentas / Limites e lateral Modelo / Fila / Quando roda / Esta semana, chip-ponte na status bar levando à Central, Mode Switch sem truncar o nome: o atalho some quando não cabe): clippy de ui, agent_ui e workspace ok, testes novos de central rodados e passando, não validada no app; lacunas da fase 3 por falta de dado: modelo de reserva, fila de pedidos ainda não iniciados (a Fila mostra as execuções do agente esperando você ou rodando), "aprovados" virou "concluídas" (execuções com sucesso), conversa entre agentes e troca de modelo na Atividade, aprovação em um clique (abre a thread), "Começou/Terminou" usam o título do pedido, o resumo ou o gatilho (não há nome de rotina), o painel do agente de um projeto recém-aberto pode demorar (o composer espera até 10 s e avisa se não carregar) |
| 15 | [Agente: usar as docks sem abri-las](15-agente-docks.md) | 26 · Agente | G | 14 | fases 1–6 feitas no PR #1 (958cc25fd3, 595809a7c9, aa49d30456, 3ef08b00c6, 0988a08e0d e o commit da fase 6); clippy dos crates tocados e testes novos ok no macOS, não validado no app. Fase 1: `AgentMark` (16/24/40/72) com anel pronto/pensando/aguardando/usando dock, no topo da thread, na 1ª mensagem de cada resposta e na Central. Fase 2: `database_connections` e `database_query`/`database_schema`/`open_query` abrindo e conectando o Banco sozinhos (com `connection`). Fase 3: Elastic abre e conecta sozinho; `api_send` mostra a dock API e a aba do request sem tirar o foco; Docker já abria. Fase 4: card de dock (ícone, frase, pill de risco, prévia do SQL/ES|QL/request, botões de permissão) e card "Este projeto não tem banco salvo"; resultado do Banco já era tabela com "Abrir no Banco". Fase 5: aba da dock com a marca e borda/brilho violeta (âmbar esperando confirmação); dock aberta pelo agente some 30 s depois, salvo se o usuário entrou nela. Fase 6: faixa "O agente está usando o …" com Parar e Ver na thread no Banco, API, Docker e Elastic; marca nas abas de SQL escritas pelo agente e de requests enviados por ele. Pendente: opções escolhíveis no card (conexões, ambientes, containers) e "usada por último" nele, já que leitura não pede mais confirmação e escrita de banco em produção não tem ferramenta própria; o redesenho completo das telas em ilha (navegação à esquerda, sub-abas Resultado/Plano/Histórico, Params/Headers/Body, tabela de containers com saúde) e a linha do container em ação com a marca; "Usando o <dock> · <item>" no cabeçalho da thread |

**Por que essa ordem:** 1 e 2 são pequenos, independentes e resolvem dores do dia a dia (MCP caindo
no lugar errado, se perder nas threads). 3 muda onde as configs e as contas moram, então vem antes de
4: Lançamentos começa lendo contas do perfil e ganha "só este projeto" quando Projetos chegar na fase 3.

## Como executar um plano

1. Abrir o board citado no plano e exportar o PNG para comparar lado a lado (skill `asylum-flow-design`
   / `asylum-ui-impl`).
2. Antes de mexer em código: as duas linhas `> [!IMPORTANT]` no topo do `README.md` (regra do CLAUDE.md).
3. Seguir as fases do plano; cada fase termina compilando, com `./script/clippy` limpo nos crates tocados
   e testes do que tem lógica (merge de configs, parsers, polling).
4. Textos novos via `i18n::t!` (en + pt-BR), nunca literal.
5. Validar no app (perfil real) antes de marcar como feito; anotar aqui o commit.

## Itens que ainda vão entrar

Novos desenhos ganham o próximo número (`05-…`). Se um desenho mexer num plano existente, atualizar
o plano em vez de criar outro.
