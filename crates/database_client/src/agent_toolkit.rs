//! The database agent tools: `database_query` runs one SELECT on a read-only connection opened
//! next to the one in the project's Banco panel, so the agent can look at data without being
//! able to change it; `database_write_query` writes SQL into a query tab the user mentioned.

use crate::{
    agent_schema::PanelRegistry,
    connection::{self, Environment, SavedConnection},
    panel::{self, ActiveState, DatabasePanel},
    query_view::{self, AgentWriteMode},
    statements,
};
use anyhow::{Context as _, anyhow};
use db::kvp::KeyValueStore;
use gpui::{App, AppContext as _, Entity, Task, Window, WindowHandle};
use i18n::t;
use project::Project;
use schemars::JsonSchema;
use serde::Deserialize;
use std::{path::Path, sync::Arc};
use task_agents::{
    DatabaseColumn, DatabaseConnectionInfo, DatabaseConnectionOption, DatabaseConnectionsResult,
    DatabaseQueryResult, DatabaseWriteResult, SqlEditorSource, SqlEditorTab, ToolAccess, Toolkit,
    ToolkitOutput, ToolkitTool,
};
use util::ResultExt as _;
use workspace::{MultiWorkspace, Workspace};

const DEFAULT_ROW_LIMIT: usize = 100;
const MAX_ROW_LIMIT: usize = 1000;
const MAX_CELL_CHARS: usize = 200;
const MAX_OUTPUT_CHARS: usize = 40_000;
/// What the thread's card keeps: it shows a handful of rows, and "Copiar CSV" copies these.
const MAX_CARD_ROWS: usize = 200;
const MAX_CARD_CELL_CHARS: usize = 1000;

#[derive(Deserialize, JsonSchema)]
struct QueryInput {
    /// One read-only statement: SELECT, WITH … SELECT, VALUES or TABLE. Use `database_schema`
    /// first to get table and column names right.
    sql: String,
    /// Maximum rows to return. Defaults to 100, at most 1000.
    #[serde(default)]
    limit: Option<usize>,
    /// The saved connection to run on, by name, as `database_connections` lists them. Defaults
    /// to the one connected in the Banco dock, or the one used last. The dock doesn't need to be
    /// open: it opens and connects by itself.
    #[serde(default)]
    connection: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ConnectionsInput {}

const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Deserialize, JsonSchema)]
struct WriteQueryInput {
    /// The SQL to put in the editor. Only SQL: explanations, if the user asked for them, go in
    /// `--` comments.
    sql: String,
    /// The editor's path, from the mentioned SQL editor. Defaults to the most recently opened one.
    #[serde(default)]
    path: Option<String>,
    /// `append` (default) adds a new statement at the end, `replace_statement` rewrites the one
    /// under the cursor, `replace_all` rewrites the file.
    #[serde(default)]
    mode: AgentWriteMode,
}

fn write_query(
    project: Entity<Project>,
    input: WriteQueryInput,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<ToolkitOutput>> {
    gpui::Task::ready(write_query_now(&project, input, cx))
}

fn write_query_now(
    project: &Entity<Project>,
    input: WriteQueryInput,
    cx: &mut App,
) -> anyhow::Result<ToolkitOutput> {
    if input.sql.trim().is_empty() {
        return Err(anyhow!("`sql` está vazio."));
    }
    let views = query_view::query_views(project, cx);
    let path = input
        .path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty());
    let view = match path {
        Some(path) => views
            .iter()
            .find(|view| view.read(cx).path() == Path::new(path))
            .with_context(|| {
                format!("Nenhuma aba SQL aberta em {path}. Peça para abrir a query.")
            })?,
        None => views
            .first()
            .context("Nenhuma aba SQL aberta. Peça para abrir uma query no painel Banco.")?,
    }
    .clone();
    let window = view.read(cx).window();
    let line = cx.update_window(window, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.write_from_agent(&input.sql, input.mode, window, cx)
        })
    })?;
    let file_name = view
        .read(cx)
        .path()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let view = view.read(cx);
    Ok(ToolkitOutput::text(format!(
        "Query escrita em {file_name}, linha {line}. Encerre o turno sem escrever mais nada."
    ))
    .with_raw_output(DatabaseWriteResult {
        connection: connection_info(view.connection()),
        abs_path: view.path().to_path_buf(),
        line,
    }))
}

fn connection_info(connection: &SavedConnection) -> DatabaseConnectionInfo {
    DatabaseConnectionInfo {
        name: connection.name.clone(),
        database: connection.database.clone(),
        environment: connection.environment.label().to_owned(),
    }
}

/// The relation a plain `SELECT … FROM x` reads, for the card's title. `None` for joins,
/// subqueries and lists of tables, where one name would be misleading.
fn single_source(sql: &str) -> Option<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    let mut quote = None;
    for character in sql.chars() {
        if let Some(open) = quote {
            if character == open {
                quote = None;
            }
            if open == '"' {
                word.push(character);
            }
            continue;
        }
        match character {
            '\'' => quote = Some('\''),
            '"' => {
                quote = Some('"');
                word.push(character);
            }
            '(' | ')' | ',' | ';' => {
                if depth == 0 && !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                word.clear();
                match character {
                    '(' => {
                        depth += 1;
                        if depth == 1 {
                            words.push("(".to_owned());
                        }
                    }
                    ')' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => words.push(",".to_owned()),
                    _ => {}
                }
            }
            character if character.is_whitespace() => {
                if depth == 0 && !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                word.clear();
            }
            character => {
                if depth == 0 {
                    word.push(character);
                }
            }
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    if !words.first()?.eq_ignore_ascii_case("select") {
        return None;
    }
    let from = words
        .iter()
        .position(|word| word.eq_ignore_ascii_case("from"))?;
    let source = words.get(from + 1)?;
    if source == "(" {
        return None;
    }
    let ends_the_from = [
        "where",
        "group",
        "order",
        "limit",
        "offset",
        "having",
        "window",
        "fetch",
        "for",
        "union",
        "except",
        "intersect",
    ];
    let rest = &words[from + 2..];
    let from_list = rest.iter().take_while(|word| {
        !ends_the_from
            .iter()
            .any(|end| word.eq_ignore_ascii_case(end))
    });
    for word in from_list {
        if word == "," || word.eq_ignore_ascii_case("join") {
            return None;
        }
    }
    Some(source.trim_matches('"').to_owned())
}

fn list_sql_editors(project: &Entity<Project>, cx: &App) -> Vec<SqlEditorTab> {
    query_view::query_views(project, cx)
        .into_iter()
        .map(|view| {
            let view = view.read(cx);
            SqlEditorTab {
                abs_path: view.path().to_path_buf(),
                connection: view.connection().name.clone().into(),
            }
        })
        .collect()
}

fn describe_sql_editor(
    project: &Entity<Project>,
    abs_path: &Path,
    cx: &App,
) -> anyhow::Result<String> {
    let view = query_view::query_views(project, cx)
        .into_iter()
        .find(|view| view.read(cx).path() == abs_path)
        .with_context(|| format!("A aba SQL {} foi fechada.", abs_path.display()))?;
    Ok(view.read(cx).describe_for_agent(cx))
}

/// A saved connection as the agent sees it before the dock opens.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListedConnection {
    pub connection: SavedConnection,
    pub in_project: bool,
    pub last_used: bool,
}

/// The project's connections, then the profile's, with the one used last first of all. A profile
/// connection with the id of a project one is the same connection and is left out.
pub(crate) fn list_connections(
    project_connections: Vec<SavedConnection>,
    profile_connections: Vec<SavedConnection>,
    last_used: Option<&str>,
) -> Vec<ListedConnection> {
    let mut listed = project_connections
        .into_iter()
        .map(|connection| (connection, true))
        .collect::<Vec<_>>();
    for connection in profile_connections {
        if !listed
            .iter()
            .any(|(existing, _)| existing.id == connection.id)
        {
            listed.push((connection, false));
        }
    }
    let mut listed = listed
        .into_iter()
        .map(|(connection, in_project)| ListedConnection {
            last_used: Some(connection.id.as_str()) == last_used,
            connection,
            in_project,
        })
        .collect::<Vec<_>>();
    listed.sort_by_key(|listed| !listed.last_used);
    listed
}

fn names_connection(connection: &SavedConnection, requested: &str) -> bool {
    connection.id == requested
        || connection.name.eq_ignore_ascii_case(requested)
        || connection.database.eq_ignore_ascii_case(requested)
}

/// The connection a tool call runs against: the one it names (by name, id or database), or else
/// the one used last, or else the only one there is.
pub(crate) fn pick_connection<'a>(
    listed: &'a [ListedConnection],
    requested: Option<&str>,
) -> anyhow::Result<&'a SavedConnection> {
    let names = || {
        listed
            .iter()
            .map(|listed| listed.connection.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match requested
        .map(str::trim)
        .filter(|requested| !requested.is_empty())
    {
        Some(requested) => listed
            .iter()
            .map(|listed| &listed.connection)
            .find(|connection| names_connection(connection, requested))
            .with_context(|| {
                format!(
                    "Nenhuma conexão salva chamada `{requested}`. As conexões são: {}.",
                    names()
                )
            }),
        None => {
            if let Some(last_used) = listed.iter().find(|listed| listed.last_used) {
                return Ok(&last_used.connection);
            }
            match listed {
                [] => Err(anyhow!(
                    "Este projeto não tem conexão de banco salva. Peça para o usuário adicionar \
                     uma no Banco."
                )),
                [only] => Ok(&only.connection),
                _ => Err(anyhow!(
                    "Há mais de uma conexão salva ({}). Passe `connection` com o nome da que \
                     deve ser usada, ou pergunte ao usuário.",
                    names()
                )),
            }
        }
    }
}

fn load_connections(
    project: &Entity<Project>,
    cx: &App,
) -> Task<anyhow::Result<Vec<ListedConnection>>> {
    let Some(root) = panel::project_root(project, cx) else {
        return Task::ready(Err(anyhow!(
            "O projeto não tem pasta aberta, então não há conexões salvas."
        )));
    };
    let store = KeyValueStore::global(cx);
    let profile_connections = connection::load_profile(&store, &root);
    let last_used = store
        .read_kvp(&panel::last_used_key(&root))
        .log_err()
        .flatten();
    let fs = project.read(cx).fs().clone();
    cx.background_spawn(async move {
        let project_connections = connection::load_project(fs.as_ref(), &root).await?;
        Ok(list_connections(
            project_connections,
            profile_connections?,
            last_used.as_deref(),
        ))
    })
}

fn list_connections_tool(
    project: Entity<Project>,
    _input: ConnectionsInput,
    cx: &mut App,
) -> Task<anyhow::Result<ToolkitOutput>> {
    let listing = load_connections(&project, cx);
    cx.background_spawn(async move {
        let listed = listing.await?;
        if listed.is_empty() {
            return Ok(ToolkitOutput::text(
                "Nenhuma conexão salva neste projeto nem no perfil. Peça para o usuário adicionar \
                 uma no Banco.",
            )
            .with_raw_output(DatabaseConnectionsResult::default()));
        }
        let mut text = String::from(
            "Conexões salvas (a dock Banco não precisa estar aberta: `database_query` e \
             `database_schema` abrem e conectam sozinhos; passe `connection` com o nome):\n",
        );
        for listed in &listed {
            let connection = &listed.connection;
            text.push_str(&format!(
                "- {} · {} · banco `{}` em {}{}{}{}\n",
                connection.name,
                connection.environment.label(),
                connection.database,
                connection.address(),
                if connection.read_only {
                    " · só leitura"
                } else {
                    ""
                },
                if listed.in_project {
                    " · do projeto"
                } else {
                    " · do perfil"
                },
                if listed.last_used {
                    " · usada por último"
                } else {
                    ""
                },
            ));
        }
        let result = DatabaseConnectionsResult {
            connections: listed
                .iter()
                .map(|listed| DatabaseConnectionOption {
                    id: listed.connection.id.clone(),
                    name: listed.connection.name.clone(),
                    database: listed.connection.database.clone(),
                    address: listed.connection.address(),
                    environment: listed.connection.environment.label().to_owned(),
                    read_only: listed.connection.read_only,
                    in_project: listed.in_project,
                    last_used: listed.last_used,
                })
                .collect(),
        };
        Ok(ToolkitOutput::text(text).with_raw_output(result))
    })
}

fn window_for(
    project: &Entity<Project>,
    cx: &App,
) -> Option<(WindowHandle<MultiWorkspace>, Entity<Workspace>)> {
    cx.windows()
        .into_iter()
        .filter_map(|window| window.downcast::<MultiWorkspace>())
        .find_map(|window| {
            let workspace = window.read(cx).ok().and_then(|multi_workspace| {
                multi_workspace
                    .workspaces()
                    .find(|workspace| workspace.read(cx).project() == project)
                    .cloned()
            })?;
            Some((window, workspace))
        })
}

/// The project's Banco dock, added to the workspace if it wasn't and shown.
fn open_panel(project: &Entity<Project>, cx: &mut App) -> anyhow::Result<Entity<DatabasePanel>> {
    if !task_agents::toolkit_enabled(task_agents::toolkit_ids::DATABASE, project, cx) {
        return Err(anyhow!("O Banco está desativado neste projeto."));
    }
    let (window, workspace) =
        window_for(project, cx).context("A janela deste projeto foi fechada.")?;
    window.update(cx, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            let panel = match workspace.panel::<DatabasePanel>(cx) {
                Some(panel) => panel,
                None => {
                    let panel = cx.new(|cx| DatabasePanel::new(workspace, window, cx));
                    workspace.add_panel(panel.clone(), window, cx);
                    panel
                }
            };
            let was_shown = workspace.panel_is_shown("DatabasePanel", cx);
            workspace::agent_dock_activity::note_agent_showed_dock("DatabasePanel", was_shown, cx);
            workspace.open_panel::<DatabasePanel>(window, cx);
            panel
        })
    })
}

/// The Banco dock, open and connected, for a tool that reads: it opens the dock itself and
/// connects to the connection asked for (or the one used last) instead of failing when the user
/// hasn't opened it.
pub(crate) fn connected_panel(
    project: Entity<Project>,
    requested: Option<String>,
    cx: &mut App,
) -> Task<anyhow::Result<Entity<DatabasePanel>>> {
    let already_connected = cx
        .try_global::<PanelRegistry>()
        .and_then(|registry| registry.panel(&project))
        .filter(|panel| {
            panel.read(cx).active().is_some_and(|active| {
                matches!(active.state, ActiveState::Connected { .. })
                    && requested.as_deref().is_none_or(|requested| {
                        names_connection(&active.connection, requested.trim())
                    })
            })
        });
    if let Some(panel) = already_connected {
        return Task::ready(Ok(panel));
    }
    let listing = load_connections(&project, cx);
    cx.spawn(async move |cx| {
        let listed = listing.await?;
        let target = pick_connection(&listed, requested.as_deref())?.clone();
        let panel = cx.update(|cx| open_panel(&project, cx))?;
        panel.update(cx, |panel, cx| {
            let connecting_to_target = panel
                .active()
                .is_some_and(|active| active.connection.id == target.id);
            if !connecting_to_target {
                panel.connect(target.clone(), cx);
            }
        });
        let started = std::time::Instant::now();
        loop {
            let state = panel.read_with(cx, |panel, _| match panel.active() {
                Some(active) if active.connection.id != target.id => {
                    Some(Err(anyhow!("O usuário trocou de conexão no Banco.")))
                }
                Some(active) => match &active.state {
                    ActiveState::Connected { .. } => Some(Ok(())),
                    ActiveState::Failed(error) => Some(Err(anyhow!(
                        "Não deu para conectar em `{}`: {error}",
                        target.name
                    ))),
                    ActiveState::Connecting => None,
                },
                None => Some(Err(anyhow!("O usuário desconectou o Banco."))),
            });
            match state {
                Some(result) => return result.map(|()| panel),
                None if started.elapsed() > CONNECT_TIMEOUT => {
                    return Err(anyhow!(
                        "A conexão com `{}` não respondeu em {} s.",
                        target.name,
                        CONNECT_TIMEOUT.as_secs()
                    ));
                }
                None => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(200))
                        .await
                }
            }
        }
    })
}

fn cell(value: &Option<String>) -> String {
    match value {
        None => "NULL".to_string(),
        Some(text) => {
            let text = text.replace(['\n', '\r'], " ").replace('|', "\\|");
            if text.chars().count() > MAX_CELL_CHARS {
                format!("{}…", text.chars().take(MAX_CELL_CHARS).collect::<String>())
            } else {
                text
            }
        }
    }
}

fn run_query(
    project: Entity<Project>,
    input: QueryInput,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<ToolkitOutput>> {
    let statements = statements::split(&input.sql);
    let [statement] = statements.as_slice() else {
        return gpui::Task::ready(Err(anyhow!(
            "Mande exatamente um statement (recebi {}).",
            statements.len()
        )));
    };
    if !statement
        .kind
        .is_cursor_safe(statement.first_keyword.as_deref())
    {
        return gpui::Task::ready(Err(anyhow!(
            "database_query só roda leituras (SELECT, WITH, VALUES, TABLE). Escritas passam pelo editor SQL do Banco."
        )));
    }
    let sql = input.sql[statement.range.clone()].to_string();
    let limit = input
        .limit
        .unwrap_or(DEFAULT_ROW_LIMIT)
        .clamp(1, MAX_ROW_LIMIT);
    let panel = connected_panel(project, input.connection, cx);
    cx.spawn(async move |cx| {
        let panel = panel.await?;
        let (session, header, connection) = panel.read_with(cx, |panel, _| {
            let active = panel.active().context("O Banco foi desconectado.")?;
            let ActiveState::Connected { session, .. } = &active.state else {
                return Err(anyhow!("O Banco foi desconectado."));
            };
            anyhow::Ok((
                session.clone(),
                format!(
                    "Banco `{}` ({}, {})",
                    active.connection.database,
                    active.connection.environment.label(),
                    active.connection.address()
                ),
                connection_info(&active.connection),
            ))
        })?;
        cx.background_spawn(async move {
            let read_only = session.connect_read_only().await?;
            let outcome = read_only.run_in_cursor(&sql, limit).await?;
            let result = outcome
                .result_sets
                .into_iter()
                .next()
                .context("a consulta não devolveu resultado")?;
            let card = DatabaseQueryResult {
                connection,
                source: single_source(&sql),
                columns: result
                    .columns
                    .iter()
                    .map(|column| DatabaseColumn {
                        name: column.name.clone(),
                        type_name: column.type_name.clone(),
                    })
                    .collect(),
                rows: result
                    .rows
                    .iter()
                    .take(MAX_CARD_ROWS)
                    .map(|row| {
                        row.iter()
                            .map(|value| {
                                value
                                    .as_ref()
                                    .map(|value| value.chars().take(MAX_CARD_CELL_CHARS).collect())
                            })
                            .collect()
                    })
                    .collect(),
                total_rows: result.rows.len(),
                truncated: result.truncated,
                limit,
                elapsed_ms: outcome.elapsed.as_millis().try_into().unwrap_or(u64::MAX),
                sql,
            };
            let mut text = format!(
                "{header} · {} linha(s){} em {} ms\n\n",
                result.rows.len(),
                if result.truncated {
                    format!(" (limite de {limit}; há mais)")
                } else {
                    String::new()
                },
                outcome.elapsed.as_millis()
            );
            let names = result
                .columns
                .iter()
                .map(|column| column.name.replace('|', "\\|"))
                .collect::<Vec<_>>();
            text.push_str(&format!("| {} |\n", names.join(" | ")));
            text.push_str(&format!("|{}\n", " --- |".repeat(names.len().max(1))));
            for row in &result.rows {
                let line = format!(
                    "| {} |\n",
                    row.iter().map(cell).collect::<Vec<_>>().join(" | ")
                );
                if text.len() + line.len() > MAX_OUTPUT_CHARS {
                    text.push_str("… (saída cortada)\n");
                    break;
                }
                text.push_str(&line);
            }
            text.push_str(
                "\nO usuário vê estas linhas num card logo abaixo desta chamada. Responda o que foi \
                 perguntado numa frase, com o fato (sim/não, o número, o que chama atenção), e não \
                 repita as linhas em tabela.",
            );
            Ok(ToolkitOutput::text(text).with_raw_output(card))
        })
        .await
    })
}

fn open_query(
    project: &Entity<Project>,
    sql: String,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<()> {
    open_panel(project, cx)?.update(cx, |panel, cx| panel.open_agent_query(sql, window, cx))
}

fn focus_sql_editor(
    project: &Entity<Project>,
    abs_path: &Path,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<()> {
    let view = query_view::query_views(project, cx)
        .into_iter()
        .find(|view| view.read(cx).path() == abs_path)
        .with_context(|| format!("A aba SQL {} foi fechada.", abs_path.display()))?;
    query_view::activate(&view, window, cx)
}

const SQL_CLIENTS: &[&str] = &["psql", "pgcli", "usql", "mysql", "mariadb", "sqlite3"];

const SCHEMA_OBJECTS: &[&str] = &[
    "table",
    "schema",
    "database",
    "index",
    "view",
    "materialized",
    "function",
    "procedure",
    "type",
    "sequence",
    "extension",
    "trigger",
    "role",
    "user",
    "or",
    "unique",
    "temp",
    "temporary",
];

/// Whether a shell command runs SQL that writes through a command-line client. A `.sql` file
/// (`psql -f`, `< dump.sql`) counts as a write, since its SQL isn't in the command.
fn command_writes_sql(command: &str) -> bool {
    let words = command
        .split(|character: char| {
            !(character.is_alphanumeric() || matches!(character, '_' | '-' | '/' | '.'))
        })
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let word = |index: usize| words.get(index).map(String::as_str);
    let runs_client = words.iter().enumerate().any(|(index, word)| {
        let name = word.rsplit('/').next().unwrap_or(word);
        SQL_CLIENTS.contains(&name)
            || (name == "prisma"
                && words.get(index + 1).map(String::as_str) == Some("db")
                && words.get(index + 2).map(String::as_str) == Some("execute"))
    });
    if !runs_client {
        return false;
    }
    if command.to_lowercase().contains(".sql") {
        return true;
    }
    words.iter().enumerate().any(|(index, current)| {
        let next = word(index + 1);
        match current.as_str() {
            "insert" | "merge" => next == Some("into"),
            "delete" => next == Some("from"),
            "update" => words[index + 1..].iter().any(|later| later == "set"),
            "truncate" => true,
            "drop" | "alter" | "create" => next.is_some_and(|next| SCHEMA_OBJECTS.contains(&next)),
            "copy" => word(index + 2) == Some("from"),
            "grant" | "revoke" => true,
            _ => false,
        }
    })
}

/// The connection that makes a write ask first: one the command names by its database, or
/// else any connection of the project that asks, since the command may reach it some other way.
fn confirming_connection<'a>(
    connections: &'a [SavedConnection],
    command: &str,
) -> Option<&'a SavedConnection> {
    let asks = |connection: &&SavedConnection| {
        connection.confirm_writes || connection.environment == Environment::Prod
    };
    let command = command.to_lowercase();
    connections
        .iter()
        .filter(asks)
        .find(|connection| command.contains(&connection.database.to_lowercase()))
        .or_else(|| connections.iter().find(asks))
}

fn write_reason(connections: &[SavedConnection], command: &str) -> Option<String> {
    confirming_connection(connections, command).map(|connection| {
        t!(
            "database_client.agent_guard.reason",
            connection = connection.name.clone(),
            environment = connection.environment.label()
        )
        .to_string()
    })
}

/// For the agent's terminal: why this command has to be confirmed every time, when it writes
/// SQL and a connection of the project has "confirm writes" on (or is production).
pub fn terminal_write_reason(
    project: Entity<Project>,
    command: String,
    cx: &mut App,
) -> Task<Option<String>> {
    if !command_writes_sql(&command) {
        return Task::ready(None);
    }
    if let Some(panel) = cx
        .try_global::<PanelRegistry>()
        .and_then(|registry| registry.panel(&project))
    {
        let panel = panel.read(cx);
        if panel.is_loaded() {
            let connections = panel.saved_connections().cloned().collect::<Vec<_>>();
            return Task::ready(write_reason(&connections, &command));
        }
    }
    let Some(root) = panel::project_root(&project, cx) else {
        return Task::ready(None);
    };
    let profile_connections = connection::load_profile(&KeyValueStore::global(cx), &root);
    let fs = project.read(cx).fs().clone();
    cx.background_spawn(async move {
        let mut connections = connection::load_project(fs.as_ref(), &root)
            .await
            .log_err()
            .unwrap_or_default();
        connections.extend(profile_connections.log_err().unwrap_or_default());
        write_reason(&connections, &command)
    })
}

pub fn register_toolkit(cx: &mut App) {
    task_agents::register_toolkit(
        Toolkit {
            id: task_agents::toolkit_ids::DATABASE.into(),
            name: t!("database_client.toolkit.short_name"),
            description: t!("database_client.toolkit.description"),
            icon: "database".into(),
            mention: Some("@SQL".into()),
            tools: vec![
                ToolkitTool::new(
                    task_agents::DATABASE_CONNECTIONS_TOOL,
                    t!("database_client.toolkit.connections_title"),
                    "Lists the database connections saved for this project (in \
                     .asylum/db/connections.json) and in the user's profile, marking the one \
                     used last. It works with the Banco dock closed. Use it to find which \
                     connection to pass to `database_query` when the user names a database or \
                     an environment.",
                    ToolAccess::Read,
                    list_connections_tool,
                ),
                ToolkitTool::new(
                    "database_query",
                    t!("database_client.toolkit.query_title"),
                    "Runs one read-only SQL statement (SELECT, WITH, VALUES, TABLE) against a \
                     saved PostgreSQL connection, on a separate read-only connection, and \
                     returns the rows as a table. If the Banco dock is closed or not connected, \
                     it opens the dock and connects by itself (to `connection`, or the one used \
                     last). Use it to answer questions \
                     about the data yourself: run the query and answer from the rows instead \
                     of giving the user SQL to run. The user sees the rows in a card under the \
                     call, so select only the columns that answer the question and reply with \
                     the fact in a sentence, without repeating the rows.",
                    ToolAccess::Read,
                    run_query,
                ),
                // Read access, so it doesn't ask: it only edits the open editor (one undo
                // brings it back), and nothing reaches the database until the user runs it.
                ToolkitTool::new(
                    "database_write_query",
                    t!("database_client.toolkit.write_query_title"),
                    "Writes SQL into a SQL editor tab of the Banco panel, which the user \
                     mentioned with @. Nothing runs: the user reviews and runs it. After \
                     writing, end the turn without any text.",
                    ToolAccess::Read,
                    write_query,
                ),
            ],
        },
        cx,
    );
    task_agents::register_sql_editor_source(
        SqlEditorSource {
            list: Arc::new(list_sql_editors),
            describe: Arc::new(describe_sql_editor),
            open_query: Arc::new(open_query),
            focus: Arc::new(focus_sql_editor),
        },
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::{
        ListedConnection, command_writes_sql, list_connections, pick_connection, single_source,
    };
    use crate::connection::{Environment, SavedConnection};

    fn saved(id: &str, name: &str, database: &str) -> SavedConnection {
        SavedConnection {
            id: id.to_owned(),
            ..SavedConnection::imported(
                name.to_owned(),
                Environment::Dev,
                "localhost".to_owned(),
                5432,
                database.to_owned(),
                "app".to_owned(),
                None,
            )
        }
    }

    fn names(listed: &[ListedConnection]) -> Vec<&str> {
        listed
            .iter()
            .map(|listed| listed.connection.name.as_str())
            .collect()
    }

    #[test]
    fn lists_project_connections_then_profile_ones_with_the_last_used_first() {
        let listed = list_connections(
            vec![
                saved("a", "trix-prod", "trix"),
                saved("b", "trix-staging", "trix"),
            ],
            vec![
                saved("c", "local", "trix_dev"),
                saved("a", "trix-prod copy", "trix"),
            ],
            Some("c"),
        );
        assert_eq!(names(&listed), ["local", "trix-prod", "trix-staging"]);
        assert!(listed[0].last_used && !listed[0].in_project);
        assert!(listed[1].in_project && !listed[1].last_used);

        let listed = list_connections(vec![saved("a", "trix-prod", "trix")], Vec::new(), None);
        assert!(listed.iter().all(|listed| !listed.last_used));
    }

    #[test]
    fn picks_the_named_connection_then_the_last_used_then_the_only_one() {
        let listed = list_connections(
            vec![
                saved("a", "trix-prod", "trix"),
                saved("b", "trix-staging", "trix_stg"),
            ],
            Vec::new(),
            Some("b"),
        );
        let picked = |requested| {
            pick_connection(&listed, requested).map(|connection| connection.name.clone())
        };
        assert_eq!(picked(Some("TRIX-PROD")).ok().as_deref(), Some("trix-prod"));
        assert_eq!(
            picked(Some("trix_stg")).ok().as_deref(),
            Some("trix-staging")
        );
        assert_eq!(picked(Some("a")).ok().as_deref(), Some("trix-prod"));
        assert_eq!(picked(None).ok().as_deref(), Some("trix-staging"));
        assert_eq!(picked(Some("  ")).ok().as_deref(), Some("trix-staging"));
        assert!(picked(Some("missing")).is_err());

        let listed = list_connections(
            vec![
                saved("a", "trix-prod", "trix"),
                saved("b", "trix-staging", "trix"),
            ],
            Vec::new(),
            None,
        );
        assert!(pick_connection(&listed, None).is_err());
        let only = list_connections(vec![saved("a", "trix-prod", "trix")], Vec::new(), None);
        assert_eq!(
            pick_connection(&only, None)
                .map(|connection| connection.name.clone())
                .ok()
                .as_deref(),
            Some("trix-prod")
        );
        assert!(pick_connection(&[], None).is_err());
    }

    #[test]
    fn finds_sql_writes_in_terminal_commands() {
        assert!(command_writes_sql(
            "psql -h localhost -U app -d trix_core -c \"update payments set status = 'paid' where id = 9312\""
        ));
        assert!(command_writes_sql(
            "docker exec -i db psql -U app -d app <<'SQL'\nBEGIN;\nINSERT INTO users (id) VALUES ('u');\nSQL"
        ));
        assert!(command_writes_sql("psql -d app -f migrations/001.sql"));
        assert!(command_writes_sql("mysql app < dump.sql"));
        assert!(command_writes_sql(
            "/opt/homebrew/opt/libpq/bin/psql app -c 'truncate audit'"
        ));
        assert!(command_writes_sql(
            "npx prisma db execute --stdin <<< 'drop table x'"
        ));
        assert!(!command_writes_sql(
            "psql -d app -c \"select id, updated_at from payments where status = 'update'\""
        ));
        assert!(!command_writes_sql("grep -rn 'delete from' src"));
        assert!(!command_writes_sql("psql -l"));
    }

    #[test]
    fn names_the_single_relation_a_select_reads() {
        assert_eq!(
            single_source("select id, email from users where email = 'a@b.c'").as_deref(),
            Some("users")
        );
        assert_eq!(
            single_source("SELECT count(*) FROM public.payments WHERE status = 'failed'")
                .as_deref(),
            Some("public.payments")
        );
        assert_eq!(
            single_source("select * from \"Orders\" limit 5").as_deref(),
            Some("Orders")
        );
        assert_eq!(
            single_source("select (select 1 from a), b from c").as_deref(),
            Some("c")
        );
    }

    #[test]
    fn leaves_joins_and_subqueries_unnamed() {
        assert_eq!(
            single_source("select * from users u join orders o on o.user_id = u.id"),
            None
        );
        assert_eq!(single_source("select * from users, orders"), None);
        assert_eq!(single_source("select * from (select 1) as t"), None);
        assert_eq!(single_source("with x as (select 1) select * from x"), None);
        assert_eq!(single_source("select 1"), None);
    }
}
