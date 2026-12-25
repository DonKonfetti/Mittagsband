fn main() -> std::process::ExitCode {
    mittagsband_mcp::run(std::env::args_os().skip(1))
}
