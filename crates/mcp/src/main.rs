use drivereloaded_mcp::api::HttpDriveApi;
use drivereloaded_mcp::config::Config;
use drivereloaded_mcp::policy::Policy;
use drivereloaded_mcp::tools::DriveTools;
use rmcp::ServiceExt;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // stdout gehört dem MCP-Protokoll, Logs gehen nach stderr.
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let config = Config::from_env()?;
    tracing::info!(url = %config.api_url, scope = ?config.scope, "DriveReloaded-MCP startet über stdio");

    let api = HttpDriveApi::new(config.api_url, config.api_token)?;
    let tools = DriveTools::new(api, Policy::new(config.scope, config.vault_folders));
    tools
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
