#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod catalog;
mod connection_tools;
mod database;
mod desktop;
mod export;
mod issue;
mod mcp;
mod query_tools;
mod result_sort;
mod results;
mod table_views;
mod transfer;
#[cfg(test)]
mod workbench_tests;
mod workspace;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(export::CsvExports::default())
        .manage(workspace::Workspace::default())
        .manage(mcp::McpServer::default())
        .invoke_handler(tauri::generate_handler![
            desktop::connect,
            desktop::activate_profile,
            desktop::test_connection,
            desktop::pick_tls_ca,
            desktop::pick_sqlite_file,
            desktop::pick_import_csv,
            desktop::preview_csv_import,
            desktop::copy_rows,
            table_views::list_table_views,
            table_views::save_table_view,
            table_views::delete_table_view,
            desktop::disconnect,
            desktop::list_objects,
            desktop::list_columns,
            desktop::browser_columns,
            desktop::start_query,
            desktop::explain_query,
            export::export_csv,
            export::export_status,
            export::cancel_export,
            desktop::release_query,
            desktop::activate_database,
            desktop::sort_query,
            desktop::table_structure,
            desktop::table_page,
            desktop::apply_table_changes,
            desktop::routine_definition,
            desktop::cancel_query,
            desktop::query_status,
            desktop::read_page,
            desktop::list_accounts,
            desktop::account_schemas,
            desktop::account_detail,
            desktop::edit_account,
            desktop::list_access,
            desktop::access_detail,
            desktop::edit_access,
            desktop::prepare_index,
            desktop::apply_index,
            desktop::prepare_table_action,
            desktop::apply_table_action,
            desktop::prepare_schema,
            desktop::apply_schema,
            desktop::database_options,
            desktop::create_database,
            desktop::table_cell,
            desktop::duplicate_row_values,
            mcp::mcp_status,
            mcp::profiles::mcp_profiles,
            mcp::profiles::mcp_save_profile,
            mcp::profiles::mcp_profile_action,
            mcp::profiles::mcp_profile_token,
            mcp::mcp_start,
            mcp::mcp_stop,
        ])
        .run(tauri::generate_context!())
        .expect("Failed to start TableBee");
}
