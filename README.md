[![TableBee desktop SQL client with a SQL editor, data grid and local MCP](website/src/assets/og-en.png)](https://tablebee.dev/)

# TableBee

TableBee is a desktop SQL client for MySQL, SingleStore, PostgreSQL and SQLite built with Rust, Tauri 2 and Vue 3. Write SQL, browse schemas and review staged row edits in one workspace. Connect an AI assistant to the active session through the local MCP server.

[Download for macOS, Windows or Linux](https://tablebee.dev/download/) · [Guides](https://tablebee.dev/guides/) · [GPLv3 license](LICENSE)

## Workspace

| Area | What you can do |
| --- | --- |
| **Connections** | Test connections, group saved profiles and color-code environments. Switching profiles restores the active database, tabs, drafts and SQL journal. |
| **SQL editor** | Run a selection, the current statement or a full script. Use schema-aware completion, format SQL, save favorites and bind named parameters such as `:start_date`. Inspect `SELECT` execution plans, including indexes, estimated row counts and the raw JSON. |
| **Data grid** | Page, filter and sort on the server. Choose visible columns, inspect a row in the right-hand panel, format JSON, open related rows and duplicate a row into an insert draft. |
| **Write review** | Stage cell changes, TSV pastes, inserts and deletes, then review them before execution. TableBee can apply InnoDB drafts across tables in one transaction. |
| **Schema and users** | Inspect table definitions and routine bodies. Create tables and manage columns, foreign keys and secondary indexes. Manage server accounts, roles, direct privileges and SingleStore groups from Settings. |
| **SQL journal** | Inspect query timings, reads, writes and account changes in the lower panel. Passwords are masked in SQL generated from the Users screen. |

Use **+ SQL** to open an editor. Press **⌘ Enter** on macOS or **Ctrl Enter** on Windows and Linux to run the selection or current statement. In the grid, **⌘/Ctrl+R** refreshes the table, **⌘/Ctrl+S** opens the review, and **⌘/Ctrl+Z** undoes a change. **Shift+click** or **Shift+arrow** selects a range on the current page.

### Connection options

For SingleStore, choose **SingleStore** as the database engine and enter your endpoint hostname, port (usually `3306`) and database user. For Helios, keep **Use TLS** enabled and select `singlestore_bundle.pem` from the Cloud Portal in **CA certificate**. TableBee verifies the endpoint hostname. [SingleStore Helios TLS setup](https://docs.singlestore.com/cloud/connect-to-singlestore/connect-with-mysql/connect-with-mysql-client/connect-to-singlestore-helios-using-tls-ssl/)

SingleStore supports schema browsing, paginated tables, parameterized SQL, streaming results, JSON execution plans and CSV exports from tables and cached results. On writable tables, review and apply row edits from the grid. For read-only access, connect with a database account that has read permissions. Graphical schema changes and **Run and export** are available on MySQL profiles. Catalog browsing and bound SQL use server-side prepared statements. [SingleStore prepared statements](https://docs.singlestore.com/cloud/developer-resources/connect-with-application-development-tools/using-prepared-statements/)

For PostgreSQL, choose **PostgreSQL** as the engine and enter the host, database and user. The default port is `5432`. TLS verifies the host and the certificate chain. Select a CA certificate if your deployment uses a private CA. The schema picker changes the search path within the connected database. PostgreSQL supports the SQL editor, streamed scripts, paginated tables, execution plans, and table and cached-result CSV export. Use a database role with read privileges for read-only access. TableBee’s named-parameter dialog is available on MySQL, SingleStore and SQLite. [PostgreSQL TLS](https://www.postgresql.org/docs/current/libpq-ssl.html)

For SQLite, choose **SQLite** and browse to an existing database or use **New file** to create one. Select **Read-only** to open the existing file without write access. TableBee embeds SQLite and shows the file’s `main` schema. You can browse tables and views, inspect columns, indexes and foreign keys, stream SQL scripts, bind named values, view query plans and export tables or cached results to CSV. Review and apply row edits on writable tables. Use the SQL editor for schema changes. [SQLite read-only databases](https://www.sqlite.org/c3ref/open.html)

Use **New database** in the explorer to create a database on MySQL, SingleStore or PostgreSQL. MySQL and PostgreSQL offer encoding and collation choices from the server. SingleStore uses the server defaults.

- **Read-only profiles** allow one read statement at a time in a read-only MySQL transaction and disable structured writes in the app and MCP. The connected MySQL account's privileges determine what the server allows. [MySQL transactions](https://dev.mysql.com/doc/refman/8.0/en/set-transaction.html)
- **SSH tunnels** use OpenSSH on macOS and Linux, a key or SSH agent, and a host already trusted in `known_hosts`. TableBee continues to verify the MySQL server name when TLS is enabled. [OpenSSH](https://man.openbsd.org/)
- **macOS Keychain** can store a saved server profile’s password when you enable that option. [Apple Keychain Services](https://developer.apple.com/documentation/security/keychain-services)
- **MySQL user management** reads `mysql.user` and `mysql.db` with the active account's permissions. Use Roles to assign direct privileges and memberships. Dynamic and object-level grants are available through the SQL editor. MySQL account-management statements can commit implicitly. The journal records which operations completed if a change is interrupted. [MySQL implicit commits](https://dev.mysql.com/doc/refman/8.0/en/implicit-commit.html)

### Large results and CSV

Rust streams query results into indexed temporary files. You can browse pages while a query is still running. Vue requests up to 100 rows per page and renders the cells around the viewport. Integers and decimals travel as text to preserve their precision.

The result cache holds up to eight executions for the active connection within a 512 MiB disk budget. Each execution can hold up to 32 result sets of up to 512 columns. Sorting finished results indexes rows on disk in batches. The grid previews values larger than 1 KiB and binary cells. The driver accepts MySQL packets of up to 16 MiB. Cancelling requests `KILL QUERY` from a second connection and releases the session used to run the query.

Table exports preserve filters, sort order and visible columns across pages. **Run and export** executes a read on a dedicated MySQL session with the active database and supplied parameters. **Export received results** uses the cached values, which can include previews. CSV exports encode binary values as hex and SQL `NULL` as an unquoted `\N`. TableBee publishes the file after the export completes and removes the temporary file if you cancel.

Use the table export dialog for CSV or SQL. SQL exports can include structure, data, or both. Choose the active filters or the whole table. The database explorer also offers a dump of the database or selected tables. Server dumps use the local `mysqldump` client for MySQL and SingleStore or `pg_dump` for PostgreSQL. PostgreSQL table structure exports also use `pg_dump`. MySQL and SingleStore dumps require a connection the native client can verify, so profiles combining an SSH tunnel and TLS can use table exports. SingleStore logical dumps include tables and views and can reflect writes made during the export. A complete SQLite dump is a database snapshot.

The grid context menu copies rows as JSON, CSV or INSERT. TableBee reads exact values by primary key when a stable key is available. Query results can be copied as JSON or CSV when the cached values are complete. CSV import previews the column mapping and rejected records, then stages valid batches of up to 500 inserts for the existing changes review. Saved table views remember filters, sort order and visible columns.

## Grid edits and server access

TableBee stages inserts, edits and deletes for review before applying the batch in one transaction on all four engines. An existing row needs a primary key to be edited or deleted. The grid previews binary and oversized values.

**Settings → Users** manages MySQL, SingleStore and PostgreSQL accounts. PostgreSQL uses login attributes and direct schema privileges. **Roles** manages role privileges and direct members on the three servers. SingleStore uses **Groups** to associate roles with users. SQLite uses file permissions and its read-only profile. The SQL journal records these operations with passwords redacted.

## Local MCP

Open **Settings → MCP**, choose a port and select **Start**. The Streamable HTTP endpoint defaults to `http://127.0.0.1:7410/mcp`. The server starts on demand. [MCP transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

Under **MCP profiles**, create one profile per assistant, choose the saved connections it may use, and set each to read-only or read/write. **Copy profile configuration** provides a distinct server entry and bearer token for Codex or Claude Code. The assistant uses `list_profiles` and `activate_profile` to open a connection in its own session. This keeps its queries and results separate from the desktop connection and from other clients. Rotate or delete a profile to revoke its token. Saving access changes closes that profile's existing sessions.

For server databases, use separate SQL accounts with the required database, table or view privileges. Read-only MCP connections restrict TableBee's write tools and accept one read statement at a time. PostgreSQL and MySQL run these statements in read-only transactions. SingleStore uses a single checked statement and relies on the SQL account's grants for database-side enforcement. SQLite opens the file in read-only mode. On macOS, TableBee can use a password already saved in Keychain. Otherwise, open the connection in TableBee once per launch to make its credentials available to MCP.

Tools such as `prepare_query`, `prepare_table_changes`, `prepare_account`, `prepare_access`, `prepare_index` and `prepare_schema` return a review before `apply_review` runs the operation. Reviews are scoped to the client, connection and operation. Each scoped session has its own SQL journal, where generated account statements mask passwords.

Use `copy_rows` with keys returned by `table_page` to format exact server rows. `export_json`, `export_sql` and `dump_database` use the local save dialog and the same status and cancellation tools as CSV exports. A table SQL export can include `DROP IF EXISTS` through the `dropExisting` option. Use `prepare_table_action` to review cloning the result of a SELECT, emptying a table or dropping an object before applying the change. `preview_csv_import` accepts CSV text and a column mapping. `prepare_csv_import` returns a review for a valid batch.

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
  cargo test --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored \
  --skip connects_to_mysql_through_openssh --skip connects_to_singlestore_and_browses_streamed_rows \
  --skip connects_to_postgres_and_streams_queries
```

The SSH test needs an OpenSSH server with TCP forwarding enabled. Set `TABLEBEE_TEST_SSH_CONFIG` to a JSON file containing the test profile's SSH options.

```sh
TABLEBEE_TEST_MYSQL_URL='mysql://user:password@127.0.0.1:3306/test' \
TABLEBEE_TEST_SSH_CONFIG='/path/to/test-ssh.json' \
  cargo test --locked --manifest-path src-tauri/Cargo.toml connects_to_mysql_through_openssh -- --ignored
```

The SingleStore integration test creates a temporary fixture table in an existing test database and exercises database creation and removal. Set `TABLEBEE_TEST_SINGLESTORE_CA` to a certificate path to exercise TLS.

```sh
TABLEBEE_TEST_SINGLESTORE_URL='mysql://user:password@127.0.0.1:3306/test' \
  cargo test --locked --manifest-path src-tauri/Cargo.toml connects_to_singlestore_and_browses_streamed_rows -- --ignored
```

The PostgreSQL integration test uses a disposable connection with privileges to create and remove test schemas and databases. Set `TABLEBEE_TEST_POSTGRES_CA` to exercise TLS.

```sh
TABLEBEE_TEST_POSTGRES_URL='postgresql://user:password@127.0.0.1:5432/test' \
  cargo test --locked --manifest-path src-tauri/Cargo.toml connects_to_postgres_and_streams_queries -- --ignored
```

### Releases and updates

The **TableBee builds** workflow packages macOS for Apple Silicon and Intel, Windows x64, Linux x64 and the static website. Release builds sign updates with TableBee's Tauri key. CI uses the stable TableBee macOS signing identity to preserve app identity across versions. The [download page](https://tablebee.dev/download/) includes macOS first-launch instructions.

TableBee checks for updates at launch and from **Settings → General**. Installing an update is a separate action and waits for active operations and pending row changes to finish. To upgrade from version 0.1.0, replace the application using a current installer.

When publishing a release under GPLv3, include a link next to the installers to the corresponding source for that build, including the scripts needed to build it. [Website and release publishing](website/README.md#publishing-installers)

### Contributing

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) with an English subject and a component scope, for example `feat(editor): add named query parameters` or `fix(results): preserve decimal precision`.

## License

Copyright © 2026 Sébastien Fontaine EI (FuryBee). TableBee is licensed under the [GNU General Public License, version 3 only](LICENSE). Third-party components retain their own licenses. See the [branding policy](TRADEMARKS.md) for the TableBee and FuryBee names, logos and app icons.
