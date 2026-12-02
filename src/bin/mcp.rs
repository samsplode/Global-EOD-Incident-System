#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    global_eod_incident_system::run_mcp_stdio()
        .await
        .map_err(std::io::Error::other)?;
    Ok(())
}
