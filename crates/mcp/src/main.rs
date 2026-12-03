use drivereloaded_mcp::api::HttpDriveApi;
use drivereloaded_mcp::config::Config;
use drivereloaded_mcp::policy::Policy;
use drivereloaded_mcp::remote::{self, Remote};
use drivereloaded_mcp::tools::DriveTools;
use rmcp::ServiceExt;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Bei stdio gehört stdout dem MCP-Protokoll, Logs gehen deshalb immer nach stderr.
    tracing_subscriber::fmt()
        // Ohne RUST_LOG gilt info, sonst bleibt das Journal des Dienstes leer (env-filter startet bei error).
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let config = Config::from_env()?;
    let policy = Policy::new(config.scope, config.vault_folders);
    let api = HttpDriveApi::new(&config.api_url, config.api_token)?;

    let Some(bind) = config.bind else {
        tracing::info!(url = %config.api_url, scope = ?config.scope, "DriveReloaded-MCP startet über stdio");
        let tools = DriveTools::new(api, policy);
        tools
            .serve(rmcp::transport::stdio())
            .await?
            .waiting()
            .await?;
        return Ok(());
    };

    let app = remote::router(Remote {
        api,
        policy,
        allowed_hosts: remote::allowed_hosts(config.public_host),
        origin: config.origin,
    });
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(url = %config.api_url, scope = ?config.scope, "DriveReloaded-MCP hört auf http://{bind}/mcp");
    axum::serve(listener, app).await?;
    Ok(())
}
