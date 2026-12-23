//! The engine without a window: for an always-on office computer, and for tests.
use hamsaye_core::{Config, Core, DEFAULT_PORT};
use std::path::PathBuf;

const HELP: &str = "hamsaye-node: Hamsaye without a window

  --data DIR        where to keep everything (default: ~/.hamsaye-node)
  --downloads DIR   where downloads go (default: DATA/downloads)
  --port N          network port (default: 45917, 0 = any)
  --http-port N     local interface port (default: 45980, 0 = any)
  --name NAME       name of this device
  --setup NAME      create an identity with this name if there is none
  --team KEY        only meet devices with the same team key
  --no-discovery    do not announce or look for others

Open the printed address in a browser on this computer to use the full interface.";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into())).init();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| ".".into());
    let mut cfg = Config {
        data: home.join(".hamsaye-node"),
        downloads: PathBuf::new(),
        port: DEFAULT_PORT,
        http_port: 45980,
        discovery: true,
        device_name: "Office node".into(),
        platform: std::env::consts::OS.into(),
        locale: std::env::var("LANG").unwrap_or_default(),
    };
    let mut setup = None;
    let mut team = None;
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut v = || a.next().ok_or_else(|| anyhow::anyhow!("{k} needs a value"));
        match k.as_str() {
            "--data" => cfg.data = v()?.into(),
            "--downloads" => cfg.downloads = v()?.into(),
            "--port" => cfg.port = v()?.parse()?,
            "--http-port" => cfg.http_port = v()?.parse()?,
            "--name" => cfg.device_name = v()?,
            "--setup" => setup = Some(v()?),
            "--team" => team = Some(v()?),
            "--no-discovery" => cfg.discovery = false,
            _ => {
                println!("{HELP}");
                return Ok(());
            }
        }
    }
    if cfg.downloads.as_os_str().is_empty() {
        cfg.downloads = cfg.data.join("downloads");
    }
    let core = Core::start(cfg).await?;
    if let Some(k) = team {
        core.set_team(&k)?;
    }
    if let Some(n) = setup {
        if core.me.read().is_none() {
            core.setup_new(&n, "", None)?;
        }
    }
    println!("{}", core.ui_url());
    tokio::signal::ctrl_c().await?;
    Ok(())
}
