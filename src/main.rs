use hyprland_mcp::mcp::DesktopServer;
use rmcp::{
    ServiceExt,
    transport::{async_rw::AsyncRwTransport, stdio},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(serve());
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
