use hyprland_mcp::mcp::DesktopServer;
use rmcp::{
    ServiceExt,
    transport::{async_rw::AsyncRwTransport, stdio},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        None => runtime.block_on(serve()),
        Some("--http") => runtime.block_on(hyprland_mcp::http::serve(hyprland_mcp::http::HttpOptions::parse(args)?)).map_err(Into::into),
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Expected no arguments (stdio), or --http --token-file PATH [--port PORT] [--proxy-host HOST] [--tailnet-ip IPv4]").into()),
    };
    // Signal every active in-memory recording before shutting down the runtime.
    hyprland_mcp::recording::shutdown();
    // A stalled native blocking handshake must not keep the process alive
    // indefinitely after the MCP peer disconnects.
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    result
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let server = DesktopServer::new();
    let (input, output) = stdio();
    // Bound incoming newline-delimited JSON-RPC before allocating a full frame.
    let transport = AsyncRwTransport::new_server(input, output).with_max_line_length(256 * 1024);
    let service = server.serve(transport).await?;
    service.waiting().await?;
    Ok(())
}
