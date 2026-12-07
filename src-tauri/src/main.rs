fn main() {
    if std::env::args().any(|arg| arg == "--mcp-memory") {
        g_harness_lib::run_memory_mcp();
        return;
    }
    g_harness_lib::run()
}
