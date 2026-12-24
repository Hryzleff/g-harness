// A release build is a GUI app: without this the Windows build also allocates a
// console window. `--mcp-memory` is spawned by `pi` as a stdio MCP server, and
// stdio keeps working under the windows subsystem — verified by piping a
// JSON-RPC handshake into the release binary, not by the console being present.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|arg| arg == "--mcp-memory") {
        g_harness_lib::run_memory_mcp();
        return;
    }
    if std::env::args().any(|arg| arg == "--mcp-office") {
        g_harness_lib::run_office_mcp();
        return;
    }
    if std::env::args().any(|arg| arg == "--mcp-gateway") {
        g_harness_lib::run_gateway_mcp();
        return;
    }
    g_harness_lib::run()
}
