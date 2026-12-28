//! Linux through xdotool and wmctrl on X11. Window pictures, AT-SPI and
//! the Wayland portal are unavailable. This adapter is unverified.

use super::{App, Capture, Computer, Guide, Node, Permissions, Window};
use chausar_kernel::{Error, Result};
use std::process::Command;

pub struct Linux;

fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let o = chausar_confine::env::apply(&mut Command::new(cmd)).args(args).output().map_err(|e| {
        Error::missing(cmd, format!("Computer control on Linux needs the {cmd} tool."))
            .recovery(format!("Install {cmd} with your system's package manager."))
            .detail(e)
    })?;
    if !o.status.success() {
        let stderr = String::from_utf8_lossy(&o.stderr);
        // A configured DISPLAY can still point to an expired or inaccessible session.
        if cmd == "wmctrl" && stderr.lines().any(|line| line.trim() == "Cannot open display.") {
            return Err(crate::capability::no_x11());
        }
        return Err(Error::unavailable(format!("{cmd} failed.")).detail(stderr));
    }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}
fn unverified(what: &str) -> Error {
    Error::unavailable(format!("{what} is not ready on Linux yet."))
        .recovery("Use Chausar on a Mac for computer control for now.")
}

impl Computer for Linux {
    fn process_start(&self, pid: i32) -> Option<u64> {
        // Field 22 follows the parenthesized command, which may contain spaces or ')'.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
    }
    fn permissions(&self) -> Permissions {
        let mut guidance = vec![];
        let display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        if wayland() {
            guidance.push(Guide {
                permission: "wayland".into(),
                steps: "Chausar cannot control apps in this Wayland session.".into(),
                settings_url: None,
            });
        } else if !display {
            guidance.push(Guide {
                permission: "session".into(),
                steps:
                    "This engine has no X11 display. Check the desktop session on the host running Chausar."
                        .into(),
                settings_url: None,
            });
        }
        guidance.push(Guide {
            permission: "window".into(),
            steps: "This host cannot share window pictures on Windows or Linux.".into(),
            settings_url: None,
        });
        Permissions {
            platform: "linux".into(),
            verified: false,
            control: display && !wayland(),
            screen: false,
            guidance,
        }
    }
    fn apps(&self) -> Result<Vec<App>> {
        let mut out = vec![];
        for w in self.windows()? {
            if !out.iter().any(|a: &App| a.pid == w.pid) {
                out.push(App {
                    pid: w.pid,
                    name: w.app.clone(),
                    bundle_id: None,
                    path: std::fs::read_link(format!("/proc/{}/exe", w.pid))
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                });
            }
        }
        Ok(out)
    }
    fn windows(&self) -> Result<Vec<Window>> {
        // wmctrl -lpG: id desktop pid x y w h host title
        let out = run("wmctrl", &["-lpG"])?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.len() < 8 {
                    return None;
                }
                let n = |i: usize| f[i].parse::<f64>().ok();
                Some(Window {
                    id: u32::from_str_radix(f[0].trim_start_matches("0x"), 16).ok()?,
                    pid: f[2].parse().ok()?,
                    app: std::fs::read_to_string(format!("/proc/{}/comm", f[2]))
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    title: Some(f[8..].join(" ")),
                    bounds: [n(3)?, n(4)?, n(5)?, n(6)?],
                    layer: 0,
                })
            })
            .collect())
    }
    fn launch(&self, app: &str) -> Result<Option<i32>> {
        let c = chausar_confine::env::apply(&mut Command::new(app))
            .spawn()
            .map_err(|e| Error::not_found("app", app).detail(e))?;
        Ok(Some(c.id() as i32))
    }
    fn focus(&self, pid: i32) -> Result<()> {
        let w = run("xdotool", &["search", "--pid", &pid.to_string(), "--onlyvisible"])?;
        let id = w.lines().next().ok_or_else(|| Error::not_found("window", &pid.to_string()))?;
        run("xdotool", &["windowactivate", "--sync", id]).map(|_| ())
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Ok(run("xdotool", &["getactivewindow", "getwindowpid"])?.trim().parse().ok())
    }
    fn tree(&self, _pid: i32, _max_nodes: usize) -> Result<Vec<Node>> {
        Err(unverified("Reading app controls through AT-SPI"))
    }
    fn press(&self, _pid: i32, _r: &str) -> Result<()> {
        Err(unverified("Pressing controls"))
    }
    fn set_value(&self, _pid: i32, _r: &str, _text: &str) -> Result<()> {
        Err(unverified("Filling in controls"))
    }
    fn click(&self, x: f64, y: f64, right: bool, count: u32) -> Result<()> {
        run(
            "xdotool",
            &[
                "mousemove",
                &format!("{}", x as i64),
                &format!("{}", y as i64),
                "click",
                "--repeat",
                &count.max(1).to_string(),
                if right { "3" } else { "1" },
            ],
        )
        .map(|_| ())
    }
    fn type_text(&self, pid: i32, text: &str) -> Result<()> {
        self.focus(pid)?;
        run("xdotool", &["type", "--delay", "8", "--", text]).map(|_| ())
    }
    fn key(&self, pid: i32, combo: &str) -> Result<()> {
        self.focus(pid)?;
        let k = combo.replace("cmd", "super").replace("return", "Return").replace("escape", "Escape");
        run("xdotool", &["key", &k]).map(|_| ())
    }
    fn scroll(&self, x: f64, y: f64, _dx: f64, dy: f64) -> Result<()> {
        let button = if dy > 0.0 { "5" } else { "4" };
        let n = ((dy.abs() / 40.0).ceil() as i64).max(1).to_string();
        run(
            "xdotool",
            &[
                "mousemove",
                &format!("{}", x as i64),
                &format!("{}", y as i64),
                "click",
                "--repeat",
                &n,
                button,
            ],
        )
        .map(|_| ())
    }
    fn screenshot(&self, _: Capture<'_>) -> Result<Vec<u8>> {
        Err(unverified("Screen pictures"))
    }
    fn owner_at(&self, _x: f64, _y: f64) -> Result<Option<i32>> {
        Err(unverified("Finding the app under a point"))
    }
}
