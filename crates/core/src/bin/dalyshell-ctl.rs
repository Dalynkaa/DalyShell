use daly_ipc::{IpcClient, IpcRequest, IpcResponse, OsdPayload, ShellSurface};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let client = IpcClient::default();

    match args.first().map(String::as_str) {
        Some("ping") => {
            if client.ping().await {
                println!("pong");
            } else {
                anyhow::bail!("dalyshell-core is not responding");
            }
        }
        Some("state") => {
            let state = client.get_state().await?;
            println!("{}", serde_json::to_string_pretty(&state)?);
        }
        Some("toggle") => {
            let surface = match args.get(1).map(String::as_str) {
                Some("launcher") => ShellSurface::Launcher,
                Some("control") => ShellSurface::Control,
                Some("notify") => ShellSurface::Notify,
                Some("osd") => ShellSurface::Osd,
                Some("overview") => ShellSurface::Overview,
                Some("power") => ShellSurface::Power,
                Some("clip") => ShellSurface::Clip,
                Some("shot") => ShellSurface::Shot,
                Some("color") => ShellSurface::Color,
                Some("media") => ShellSurface::Media,
                Some("paper") => ShellSurface::Paper,
                Some("bar") => ShellSurface::Bar,
                other => anyhow::bail!("unknown surface: {other:?}"),
            };
            match client
                .request(&IpcRequest::ToggleSurface { surface })
                .await?
            {
                IpcResponse::Ack => println!("toggled {surface:?}"),
                other => anyhow::bail!("unexpected response: {other:?}"),
            }
        }
        Some("query") => {
            let query = args.get(1).cloned().unwrap_or_default();
            match client
                .request(&IpcRequest::QueryLauncherProviders { query })
                .await?
            {
                IpcResponse::LauncherResults { items } => {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                }
                other => anyhow::bail!("unexpected response: {other:?}"),
            }
        }
        Some("osd") => {
            let label = args.get(1).cloned().unwrap_or_else(|| "Volume".into());
            let value_percent = args.get(2).and_then(|s| s.parse::<u8>().ok());
            client
                .request(&IpcRequest::TriggerOsd {
                    osd: OsdPayload {
                        kind: "volume".into(),
                        label,
                        value_percent,
                        detail: None,
                    },
                })
                .await?;
            println!("osd triggered");
        }
        _ => {
            eprintln!(
                "Usage: dalyshell-ctl <ping|state|toggle <surface>|query <text>|osd <label> [pct]>"
            );
            std::process::exit(2);
        }
    }
    Ok(())
}
