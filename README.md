[![TableBee desktop SQL client with a SQL editor, data grid and local MCP](website/src/assets/og-en.png)](https://tablebee.dev/)

# TableBee

TableBee is a desktop MySQL client built with Rust, Tauri 2 and Vue 3. Write SQL, browse schemas and edit rows in one workspace. Connect an AI assistant to the same MySQL session through the local MCP server.

[Download for macOS, Windows or Linux](https://tablebee.dev/download/) · [MySQL guides](https://tablebee.dev/guides/) · [GPLv3 license](LICENSE)

## Workspace

| Area | What you can do |
| --- | --- |
| **Connections** | Test connections, group saved profiles and color-code environments. Switching profiles restores the active database, tabs, drafts and SQL journal. |
| **SQL editor** | Run a selection, the current statement or a full script. Use schema-aware completion, format SQL, save favorites and bind named parameters such as `:start_date`. Inspect `SELECT` execution plans, including indexes, estimated row counts and the raw JSON. |
| **Data grid** | Page, filter and sort on the server. Choose visible columns, inspect a row in the right-hand panel, format JSON, open related rows and duplicate a row into an insert draft. |
| **Write review** | Stage cell changes, TSV pastes, inserts and deletes, then review them before execution. TableBee can apply InnoDB drafts across tables in one transaction. |
| **Schema and users** | Inspect table definitions and routine bodies. Create tables and manage columns, foreign keys and secondary indexes. Manage MySQL accounts, limits and direct global and database privileges from Settings. |
| **SQL journal** | Inspect query timings, reads, writes and account changes in the lower panel. Passwords are masked in SQL generated from the Users screen. |

Use **+ SQL** to open an editor. Press **⌘ Enter** on macOS or **Ctrl Enter** on Windows and Linux to run the selection or current statement. In the grid, **⌘/Ctrl+R** refreshes the table, **⌘/Ctrl+S** opens the review, and **⌘/Ctrl+Z** undoes a change. **Shift+click** or **Shift+arrow** selects a range on the current page.

### Connection options

- **Read-only profiles** allow one read statement at a time in a read-only MySQL transaction and disable structured writes in the app and MCP. The connected MySQL account's privileges determine what the server allows. [MySQL transactions](https://dev.mysql.com/doc/refman/8.0/en/set-transaction.html)
- **SSH tunnels** use OpenSSH on macOS and Linux, a key or SSH agent, and a host already trusted in `known_hosts`. TableBee continues to verify the MySQL server name when TLS is enabled. [OpenSSH](https://man.openbsd.org/)
- **macOS Keychain** can store the MySQL password for a saved profile when you enable that option. [Apple Keychain Services](https://developer.apple.com/documentation/security/keychain-services)
- **MySQL user management** reads `mysql.user` and `mysql.db` with the active account's permissions. Use the SQL editor for roles, dynamic privileges and object-level grants. MySQL account-management statements can commit implicitly. The journal records which operations completed if a change is interrupted. [MySQL implicit commits](https://dev.mysql.com/doc/refman/8.0/en/implicit-commit.html)

### Large results and CSV

Rust streams MySQL rows into indexed temporary files. You can browse pages while a query is still running. Vue requests up to 100 rows per page and renders the cells around the viewport. Integers and decimals travel as text to preserve their precision.

The result cache holds up to eight executions for the active connection within a 512 MiB disk budget. Each execution can hold up to 32 result sets of up to 512 columns. Sorting finished results indexes rows on disk in batches. The grid previews values larger than 1 KiB and binary cells. The driver accepts MySQL packets of up to 16 MiB. Cancelling requests `KILL QUERY` from a second connection and releases the session used to run the query.

Table exports preserve filters, sort order and visible columns across pages. **Run and export** executes a read on a dedicated MySQL session with the active database and supplied parameters. **Export received results** uses the cached values, which can include previews. CSV exports encode binary values as hex and SQL `NULL` as an unquoted `\N`. TableBee publishes the file after the export completes and removes the temporary file if you cancel.

## Local MCP

Open **Settings → MCP**, choose a port and select **Start**. The Streamable HTTP endpoint defaults to `http://127.0.0.1:7410/mcp`. **Copy instructions for your AI** provides setup instructions for Codex and Claude Code, plus the endpoint and authorization header for other clients. TableBee remembers the port and authorization token between launches. The server starts on demand. [MCP transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

MCP shares the app's active MySQL session and query engine. It exposes connectable profiles, database and routine discovery, paginated results, sorting, cancellation, cell inspection, execution plans, CSV export and structured writes. Tools such as `prepare_query`, `prepare_table_changes`, `prepare_account`, `prepare_index` and `prepare_schema` return a review before `apply_review` runs the operation. Reviews are scoped to the client, connection and operation. MCP activity appears in the SQL journal, where generated account statements mask passwords.

## Development

Use Node.js 22.12 or later, stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform.

```sh
npm ci
npm run tauri dev
```

The npm script looks for Cargo in standard rustup locations and `CARGO_HOME`. To use Cargo directly in a shell that cannot find it, load the rustup environment with `. "$HOME/.cargo/env"`.

| Directory | Contents |
| --- | --- |
| [`src/`](src/) | Vue workspace, connection profiles, SQL editor, grids, reviews and preferences. Tailwind CSS 4 and daisyUI 5 provide the styles. |
| [`src-tauri/`](src-tauri/) | Rust and Tauri 2 backend. The desktop commands and MCP server share the catalog, transactions, result streaming, cache and CSV export. |
| [`website/`](website/README.md) | Bilingual Astro site with product guides, legal pages and downloads driven by the release manifest. |

### Tests and builds

```sh
npm test
npx playwright install --only-shell chromium
npm run test:ui
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri build
```

Playwright runs the compiled frontend in Chromium at two window sizes. Mock Tauri commands let tests exercise profiles, SQL reviews, pagination, sorting, row drafts, structure, accounts, MCP events and update progress. The [website tests](website/README.md#development) exercise public navigation and the download manifest.

Rust integration tests use a disposable MySQL server to exercise streaming a million rows, cache eviction, transactions across tables, composite keys, read-only profiles, schema reviews, execution plans, CSV, accounts and isolation between MCP clients. The fixture needs a local MySQL administrator account for account tests.

```sh
TABLEBEE_TEST_MYSQL_URL='mysql://user:password@127.0.0.1:3306/test' \
  cargo test --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored --skip connects_to_mysql_through_openssh
```

The SSH test needs an OpenSSH server with TCP forwarding enabled. Set `TABLEBEE_TEST_SSH_CONFIG` to a JSON file containing the test profile's SSH options.

```sh
TABLEBEE_TEST_MYSQL_URL='mysql://user:password@127.0.0.1:3306/test' \
TABLEBEE_TEST_SSH_CONFIG='/path/to/test-ssh.json' \
  cargo test --locked --manifest-path src-tauri/Cargo.toml connects_to_mysql_through_openssh -- --ignored
```

### Releases and updates

The **TableBee builds** workflow packages macOS for Apple Silicon and Intel, Windows x64, Linux x64 and the static website. Release builds sign updates with TableBee's Tauri key. CI uses the stable TableBee macOS signing identity to preserve app identity across versions. The [download page](https://tablebee.dev/download/) includes macOS first-launch instructions.

TableBee checks for updates at launch and from **Settings → General**. Installing an update is a separate action and waits for active operations and pending row changes to finish. To upgrade from version 0.1.0, replace the application using a current installer.

When publishing a release under GPLv3, include a link next to the installers to the corresponding source for that build, including the scripts needed to build it. [Website and release publishing](website/README.md#publishing-installers)

### Contributing

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) with an English subject and a component scope, for example `feat(editor): add named query parameters` or `fix(results): preserve decimal precision`.

## License

Copyright © 2026 Sébastien Fontaine EI (FuryBee). TableBee is licensed under the [GNU General Public License, version 3 only](LICENSE). Third-party components retain their own licenses. See the [branding policy](TRADEMARKS.md) for the TableBee and FuryBee names, logos and app icons.
