//! `chausar deploy user@host`: set up (or upgrade, or roll back) an engine on your own Linux
//! server over your own ssh. Every step is a plain `ssh`/`scp` command, printed first; with
//! `--dry-run` nothing is run at all. The server side is `deploy/install.sh`, which keeps the
//! previous binary and rolls back by itself if the new one does not become healthy.

use anyhow::{Context, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

const INSTALL_SH: &str = include_str!("../../../deploy/install.sh");
const UNIT: &str = include_str!("../../../deploy/chausar.service");

#[derive(clap::Args, Debug, Clone)]
pub struct DeployArgs {
    /// `user@host` as you would give to ssh (aliases from ~/.ssh/config work).
    pub target: String,
    /// Show every command without running any.
    #[arg(long)]
    pub dry_run: bool,
    /// Replace the binary on an existing install, keeping the old one for rollback.
    #[arg(long, conflicts_with = "rollback")]
    pub upgrade: bool,
    /// Go back to the previous binary.
    #[arg(long)]
    pub rollback: bool,
    /// Linux binary to install. Default: dist/chausar-<arch>-linux-musl from scripts/build-linux.sh.
    #[arg(long)]
    pub binary: Option<PathBuf>,
    /// The app's built pages, served at `/` so a phone or browser gets the whole app. Default:
    /// ui/dist from `npm run build` in ui.
    #[arg(long)]
    pub ui: Option<PathBuf>,
    #[arg(long, default_value_t = 22)]
    pub port: u16,
    /// Address the engine listens on, on the server. Loopback by default: reach it through an ssh
    /// tunnel or a TLS proxy (see deploy/README.md).
    #[arg(long, default_value = "127.0.0.1:4680")]
    pub listen: String,
}

struct Runner {
    dry: bool,
}
impl Runner {
    fn run(&self, what: &str, cmd: &mut Command) -> anyhow::Result<String> {
        let shown = format!(
            "{} {}",
            cmd.get_program().to_string_lossy(),
            cmd.get_args().map(|a| shell_quote(&a.to_string_lossy())).collect::<Vec<_>>().join(" ")
        );
        println!("# {what}\n{shown}");
        if self.dry {
            return Ok(String::new());
        }
        let out =
            cmd.output().with_context(|| format!("could not run {}", cmd.get_program().to_string_lossy()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        if !out.status.success() {
            bail!("{what} failed ({}):\n{}{}", out.status, stdout, String::from_utf8_lossy(&out.stderr));
        }
        print!("{stdout}");
        Ok(stdout)
    }
}
fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@=,".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn ssh(a: &DeployArgs, remote: &str) -> Command {
    let mut c = Command::new("ssh");
    c.args(["-p", &a.port.to_string(), "-o", "BatchMode=yes", &a.target, remote]);
    c
}
fn scp(a: &DeployArgs, from: &Path, to: &str) -> Command {
    let mut c = Command::new("scp");
    c.args(["-P", &a.port.to_string(), "-o", "BatchMode=yes"]);
    if from.is_dir() {
        c.arg("-r");
    }
    c.arg(from).arg(format!("{}:{to}", a.target));
    c
}

fn local_binary(arch: &str) -> PathBuf {
    let triple = match arch {
        "aarch64" | "arm64" => "aarch64",
        _ => "x86_64",
    };
    PathBuf::from(format!("dist/chausar-{triple}-linux-musl"))
}

pub async fn run(a: DeployArgs) -> anyhow::Result<i32> {
    let r = Runner { dry: a.dry_run };
    if a.dry_run {
        println!("# Dry run: nothing below is executed.\n");
    }
    let stage = "/tmp/chausar-install";
    if a.rollback {
        r.run(
            "roll back to the previous binary",
            &mut ssh(&a, &format!("sudo sh {stage}/install.sh rollback")),
        )?;
        return Ok(0);
    }
    let arch = r.run("find the server's processor", &mut ssh(&a, "uname -m"))?;
    let arch = if a.dry_run { "x86_64".to_string() } else { arch.trim().to_string() };
    let bin = a.binary.clone().unwrap_or_else(|| local_binary(&arch));
    if !a.dry_run && !bin.exists() {
        bail!("{} is missing. Build it with scripts/build-linux.sh, or pass --binary.", bin.display());
    }
    let ui = a.ui.clone().unwrap_or_else(|| PathBuf::from("ui/dist"));
    if !a.dry_run && !ui.join("index.html").is_file() {
        bail!(
            "{} has no app in it. Build it with npm run build in ui, or pass --ui. Without it a phone or browser gets only the built-in page.",
            ui.display()
        );
    }
    let playbooks = PathBuf::from("playbooks");
    if !a.dry_run && !playbooks.is_dir() {
        bail!(
            "There is no playbooks folder here. Run this from Chausar's source folder, or the server's marketplace has no businesses in it."
        );
    }
    // The script and unit travel with this binary, so they always match it.
    let tmp = std::env::temp_dir().join(format!("chausar-deploy-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    std::fs::write(tmp.join("install.sh"), INSTALL_SH)?;
    std::fs::write(tmp.join("chausar.service"), UNIT.replace("127.0.0.1:4680", &a.listen))?;
    r.run(
        "make a staging folder",
        &mut ssh(&a, &format!("rm -rf {stage}/ui {stage}/playbooks && mkdir -p {stage}")),
    )?;
    r.run("copy the engine", &mut scp(&a, &bin, &format!("{stage}/chausar")))?;
    r.run("copy the app's pages", &mut scp(&a, &ui, &format!("{stage}/ui")))?;
    r.run("copy the playbooks", &mut scp(&a, &playbooks, &format!("{stage}/playbooks")))?;
    r.run("copy the installer", &mut scp(&a, &tmp.join("install.sh"), &format!("{stage}/install.sh")))?;
    r.run(
        "copy the service definition",
        &mut scp(&a, &tmp.join("chausar.service"), &format!("{stage}/chausar.service")),
    )?;
    let verb = if a.upgrade { "upgrade" } else { "install" };
    r.run(
        &format!("{verb} (rolls back by itself if the new engine is not healthy)"),
        &mut ssh(&a, &format!("sudo sh {stage}/install.sh {verb} {stage}")),
    )?;
    let port = a.listen.rsplit(':').next().unwrap_or("4680");
    r.run("check health", &mut ssh(&a, &format!("curl -fsS http://127.0.0.1:{port}/health")))?;
    r.run(
        "check that it serves the whole app, not the built-in page",
        &mut ssh(
            &a,
            &format!(
                "curl -fsS http://127.0.0.1:{port}/ | grep -q 'id=\"root\"' && echo 'The app is served at /.'"
            ),
        ),
    )?;
    r.run(
        "resources",
        &mut ssh(&a, "sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar doctor || true"),
    )?;
    if !a.upgrade {
        r.run(
            "make a pairing code for this computer",
            &mut ssh(&a, "sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar pair --role owner --name 'Owner computer' --minutes 10"),
        )?;
        println!(
            "\nTo connect from here, keep a tunnel open and add the server with the code above:\n  ssh -N -L 4690:127.0.0.1:{port} {}\n  chausar call servers.add '{{\"name\":\"My server\",\"url\":\"http://127.0.0.1:4690\",\"code\":\"<code>\"}}'",
            a.target
        );
    }
    let _ = std::fs::remove_dir_all(tmp);
    Ok(0)
}
