# TableBee product ideas

## Editor

- **Transaction mode per SQL tab**. Keep it off by default. Run statements on the same connection while the transaction is open, display its status, and provide explicit Commit and Rollback actions. Handle closing the tab or disconnecting with a pending transaction. Validate which statements can participate on each engine. Defer this feature.

## Grid and exports available in the workspace

- **Copy rows as JSON, CSV or INSERT**. Add a context menu for a row or selection. Use full cell values, preserve NULL and numeric precision, and offer SQL INSERT when the target table is known.
- **Export table**. Offer CSV and SQL from one dialog. For SQL, offer structure only, data only, or both. Make the row scope explicit with the current filters or the whole table. Stream output to disk with progress and cancellation.
- **Database dump**. Offer a restorable export for the database or selected tables and verify restoration on each supported engine. Include schema objects according to the selected scope.
- **CSV import preview**. Map columns, validate values and preview rejected rows before writing.
- **Saved table views**. Remember named sets of filters, sort order and visible columns for a table.

Database operations should have equivalent MCP tools and integration tests against real servers.
