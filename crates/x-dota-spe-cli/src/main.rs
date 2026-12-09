use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use x_dota_spe_core::{client, default_profile, model::TransferRequest, Engine};

const DEFAULT_DEVICE_NAME: &str = if cfg!(windows) {
    "X-Dota Windows"
} else {
    "X-Dota Mac"
};

#[derive(Parser)]
#[command(
    name = "x-dota-spe",
    version,
    about = "X-Dota SPE — trusted LAN file transfer"
)]
struct Cli {
    #[arg(long, global = true)]
    profile: Option<PathBuf>,
    #[arg(long, global = true, default_value = DEFAULT_DEVICE_NAME)]
    device_name: String,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Remote {
    #[arg(long)]
    peer: String,
    /// Override a paired device's last known IP:port (certificate remains pinned).
    #[arg(long)]
    address: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the receiving service until Ctrl-C.
    Serve {
        #[arg(long, default_value = "0.0.0.0:0")]
        bind: String,
    },
    Identity,
    Discover {
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Inspect identity; this does not establish trust.
    Inspect {
        address: String,
    },
    /// Confirm the receiver's full fingerprint, then wait for its approval.
    Pair {
        address: String,
        #[arg(long)]
        fingerprint: String,
    },
    Pending,
    Approve {
        request: String,
        #[arg(long)]
        fingerprint: String,
    },
    Reject {
        request: String,
    },
    Peers,
    Unpair {
        peer: String,
    },
    #[command(subcommand)]
    Share(ShareCommand),
    Shares {
        #[command(flatten)]
        remote: Remote,
    },
    Ls {
        #[command(flatten)]
        remote: Remote,
        #[arg(long)]
        share: String,
        #[arg(default_value = "")]
        path: String,
    },
    Upload {
        #[command(flatten)]
        remote: Remote,
        #[arg(long)]
        share: String,
        #[arg(long, default_value = "")]
        destination: String,
        /// Override the remote filename; valid only for one input file.
        #[arg(long = "as")]
        rename: Option<String>,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    Download {
        #[command(flatten)]
        remote: Remote,
        #[arg(long)]
        share: String,
        #[arg(long)]
        output: PathBuf,
        /// Override the local filename; valid only for one input file.
        #[arg(long = "as")]
        rename: Option<String>,
        #[arg(required = true)]
        paths: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ShareCommand {
    List,
    Add {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        writable: bool,
    },
    Remove {
        id: String,
    },
    Access {
        id: String,
        #[arg(long)]
        writable: bool,
    },
}

fn output(value: impl serde::Serialize, machine: bool) -> Result<()> {
    let value = serde_json::to_value(value)?;
    if machine {
        println!("{}", serde_json::to_string(&value)?);
    } else {
        println!("{}", serde_json::to_string_pretty(&value)?);
    }
    Ok(())
}

async fn resolve(engine: &Engine, remote: &Remote) -> Result<()> {
    if let Some(address) = &remote.address {
        engine.set_address(&remote.peer, address)?;
    } else {
        engine.discover().await;
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    Ok(())
}

fn file_name(path: &Path) -> Result<String> {
    Ok(path
        .file_name()
        .and_then(|n| n.to_str())
        .context("file name must be UTF-8")?
        .into())
}

async fn wait_tasks(engine: &Arc<Engine>, ids: Vec<String>, machine: bool) -> Result<()> {
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    loop {
        let snapshot = engine.snapshot().await?;
        let tasks: Vec<_> = snapshot
            .tasks
            .into_iter()
            .filter(|t| ids.contains(&t.id))
            .collect();
        if tasks
            .iter()
            .all(|t| matches!(t.state.as_str(), "completed" | "failed" | "cancelled"))
        {
            let failed = tasks.iter().any(|t| t.state != "completed");
            output(tasks, machine)?;
            anyhow::ensure!(!failed, "one or more transfers did not complete");
            return Ok(());
        }
        if !machine {
            for task in &tasks {
                eprintln!(
                    "{}: {} {}/{} bytes ({} B/s)",
                    task.request.remote_path,
                    task.state,
                    task.transferred,
                    task.total,
                    task.bytes_per_second
                );
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {},
            _ = &mut interrupt => {
                for id in &ids { engine.cancel(id); }
                // Allow Drop guards to remove partial files before runtime shutdown.
                tokio::time::sleep(Duration::from_millis(250)).await;
                bail_cancelled()?;
            }
        }
    }
}

fn bail_cancelled() -> Result<()> {
    anyhow::bail!("transfers cancelled")
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("x-dota-spe: {error:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args = Cli::parse();
    let engine = Engine::open(
        args.profile.unwrap_or_else(default_profile),
        &args.device_name,
    )?;
    let result: Result<()> = async {
    match args.command {
        Command::Serve { bind } => {
            let port = engine.start(&bind).await?;
            output(json!({"port": port, "identity": engine.store.load()?.identity}), args.json)?;
            if let Some(error) = engine.snapshot().await?.discovery_error { eprintln!("mDNS unavailable: {error}; manual IP connection remains available"); }
            eprintln!("Approve incoming requests with x-dota-spe pending / approve, using the same --profile.");
            tokio::signal::ctrl_c().await?;
        }
        Command::Identity => output(engine.store.load()?.identity, args.json)?,
        Command::Discover { seconds } => {
            engine.discover().await;
            tokio::time::sleep(Duration::from_secs(seconds.min(60))).await;
            let snapshot = engine.snapshot().await?;
            if let Some(error) = snapshot.discovery_error { anyhow::bail!("mDNS discovery unavailable: {error}"); }
            output(snapshot.devices, args.json)?;
        }
        Command::Inspect { address } => output(client::inspect(&engine.store, &address).await?.identity, args.json)?,
        Command::Pair { address, fingerprint } => {
            eprintln!("Local fingerprint: {}", engine.store.load()?.identity.fingerprint);
            eprintln!("Waiting up to 125 seconds for the other device to approve this fingerprint…");
            output(engine.pair(&address, &fingerprint).await?, args.json)?;
        }
        Command::Pending => output(engine.snapshot().await?.pending, args.json)?,
        Command::Approve { request, fingerprint } => { engine.store.approve(&request, &fingerprint)?; output(json!({"approved": request}), args.json)?; }
        Command::Reject { request } => { engine.store.reject(&request)?; output(json!({"rejected": request}), args.json)?; }
        Command::Peers => output(engine.store.load()?.peers, args.json)?,
        Command::Unpair { peer } => { engine.unpair(&peer)?; output(json!({"unpaired": peer}), args.json)?; }
        Command::Share(command) => match command {
            ShareCommand::List => output(engine.store.load()?.shares, args.json)?,
            ShareCommand::Add { path, name, writable } => {
                let name = name.unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into());
                output(engine.store.add_share(path.to_str().context("path must be UTF-8")?, &name, writable)?, args.json)?;
            }
            ShareCommand::Remove { id } => { engine.store.remove_share(&id)?; output(json!({"removed": id}), args.json)?; }
            ShareCommand::Access { id, writable } => { engine.store.set_share_writable(&id, writable)?; output(json!({"id": id, "writable": writable}), args.json)?; }
        },
        Command::Shares { remote } => { resolve(&engine, &remote).await?; output(engine.shares(&remote.peer).await?, args.json)?; }
        Command::Ls { remote, share, path } => { resolve(&engine, &remote).await?; output(engine.list(&remote.peer, &share, &path).await?, args.json)?; }
        Command::Upload { remote, share, destination, rename, files } => {
            resolve(&engine, &remote).await?;
            anyhow::ensure!(rename.is_none() || files.len() == 1, "--as requires exactly one file");
            let mut requests = Vec::new();
            for file in files {
                let name = rename.clone().unwrap_or(file_name(&file)?);
                anyhow::ensure!(x_dota_spe_core::path_guard::components(&name).map_err(anyhow::Error::msg)?.len() == 1, "--as must be a file name");
                let remote_path = if destination.is_empty() { name } else { format!("{destination}/{name}") };
                let local_path = std::path::absolute(&file)?.to_str().context("path must be UTF-8")?.into();
                requests.push(TransferRequest { peer_id: remote.peer.clone(), share_id: share.clone(), remote_path, local_path, direction: "upload".into() });
            }
            let ids = requests.into_iter().map(|r| engine.enqueue(r)).collect::<Result<Vec<_>>>()?;
            wait_tasks(&engine, ids, args.json).await?;
        }
        Command::Download { remote, share, output: directory, rename, paths } => {
            resolve(&engine, &remote).await?;
            anyhow::ensure!(directory.is_dir(), "--output must be an existing directory");
            anyhow::ensure!(rename.is_none() || paths.len() == 1, "--as requires exactly one file");
            let mut requests = Vec::new();
            for remote_path in paths {
                let name = rename.clone().unwrap_or(file_name(Path::new(&remote_path))?);
                anyhow::ensure!(x_dota_spe_core::path_guard::components(&name).map_err(anyhow::Error::msg)?.len() == 1, "--as must be a file name");
                let local_path = directory.join(name).to_str().context("path must be UTF-8")?.into();
                requests.push(TransferRequest { peer_id: remote.peer.clone(), share_id: share.clone(), remote_path, local_path, direction: "download".into() });
            }
            let ids = requests.into_iter().map(|r| engine.enqueue(r)).collect::<Result<Vec<_>>>()?;
            wait_tasks(&engine, ids, args.json).await?;
        }
    }
    Ok(())
    }.await;
    engine.stop().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_tree_has_no_conflicting_arguments() {
        Cli::command().debug_assert();
    }
}
