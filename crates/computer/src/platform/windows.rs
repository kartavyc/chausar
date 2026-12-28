//! Windows, through UI Automation driven by PowerShell. Unverified: written to the documented
//! API but never run on Windows. Only the session probe needs native bindings.

#[cfg(target_os = "windows")]
mod session;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Locked,
    Unknown,
    Unlocked,
}

use super::{App, Capture, Computer, Guide, Node, Permissions, Window};
use chausar_kernel::{Error, Result};
use serde_json::Value;
use std::process::Command;

pub struct Windows;

pub(crate) fn admin_guide() -> Guide {
    Guide {
        permission: "none".into(),
        steps: "Windows blocks control of apps opened with administrator access. If the app can run with your usual access, ask the person at that computer to open it that way.".into(),
        settings_url: None,
    }
}

fn ps(script: &str) -> Result<String> {
    let o = chausar_confine::env::apply(&mut Command::new("powershell"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| Error::unavailable("PowerShell is not available.").detail(e))?;
    if !o.status.success() {
        // PowerShell diagnostics may quote UI text or the input script.
        return Err(Error::unavailable("The Windows command failed."));
    }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}
const UIA: &str = "Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms;";

fn unverified(what: &str) -> Error {
    Error::unavailable(format!("{what} is not ready on Windows yet."))
        .recovery("Use Chausar on a Mac for computer control for now.")
}

impl Computer for Windows {
    fn process_start(&self, pid: i32) -> Option<u64> {
        ps(&format!("(Get-Process -Id {pid} -ErrorAction Stop).StartTime.ToUniversalTime().Ticks"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }
    fn windows_session(&self) -> Option<Session> {
        #[cfg(target_os = "windows")]
        return Some(session::current());
        #[cfg(not(target_os = "windows"))]
        Some(Session::Unknown)
    }
    fn permissions(&self) -> Permissions {
        Permissions {
            platform: "windows".into(),
            verified: false,
            control: true,
            screen: false,
            guidance: vec![admin_guide()],
        }
    }
    fn apps(&self) -> Result<Vec<App>> {
        let out = ps(
            "Get-Process | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object Id,ProcessName,Path | ConvertTo-Json -Compress",
        )?;
        let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
        let list = if v.is_array() { v.as_array().cloned().unwrap_or_default() } else { vec![v] };
        Ok(list
            .iter()
            .filter_map(|a| {
                Some(App {
                    pid: a["Id"].as_i64()? as i32,
                    name: a["ProcessName"].as_str()?.into(),
                    bundle_id: None,
                    path: a["Path"].as_str().map(str::to_string),
                })
            })
            .collect())
    }
    fn windows(&self) -> Result<Vec<Window>> {
        let out = ps(
            "Get-Process | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object Id,ProcessName,MainWindowTitle,@{n='H';e={[int64]$_.MainWindowHandle}} | ConvertTo-Json -Compress",
        )?;
        let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
        let list = if v.is_array() { v.as_array().cloned().unwrap_or_default() } else { vec![v] };
        Ok(list
            .iter()
            .filter_map(|a| {
                Some(Window {
                    id: a["H"].as_i64()? as u32,
                    pid: a["Id"].as_i64()? as i32,
                    app: a["ProcessName"].as_str()?.into(),
                    title: a["MainWindowTitle"].as_str().map(str::to_string),
                    bounds: [0.0; 4],
                    layer: 0,
                })
            })
            .collect())
    }
    fn launch(&self, app: &str) -> Result<Option<i32>> {
        // Only a program: Start-Process opens documents and addresses with whatever handles them.
        if !app.to_lowercase().ends_with(".exe") || app.contains("://") {
            return Err(Error::invalid("Only an app can be opened: its bundle id or the path of the app."));
        }
        let out = ps(&format!("(Start-Process -PassThru -FilePath '{}').Id", app.replace('\'', "''")))?;
        Ok(out.trim().parse().ok())
    }
    fn focus(&self, pid: i32) -> Result<()> {
        ps(&format!("(New-Object -ComObject WScript.Shell).AppActivate({pid}) | Out-Null")).map(|_| ())
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Err(unverified("Finding the front app"))
    }
    fn tree(&self, pid: i32, max_nodes: usize) -> Result<Vec<Node>> {
        let script = format!(
            "{UIA} $root=[System.Windows.Automation.AutomationElement]::RootElement; $c=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty,{pid}); $w=$root.FindFirst('Children',$c); $all=$w.FindAll('Descendants',[System.Windows.Automation.Condition]::TrueCondition); $i=0; $all | Select-Object -First {max_nodes} | ForEach-Object {{ $i++; [pscustomobject]@{{ref=\"w.$i\";role=$_.Current.ControlType.ProgrammaticName;title=$(if ($_.Current.IsPassword -eq $false) {{ $_.Current.Name }})}} }} | ConvertTo-Json -Compress"
        );
        let v: Value = serde_json::from_str(&ps(&script)?).unwrap_or(Value::Null);
        let list = if v.is_array() { v.as_array().cloned().unwrap_or_default() } else { vec![v] };
        Ok(list
            .iter()
            .map(|n| Node {
                r#ref: n["ref"].as_str().unwrap_or("").into(),
                subrole: None,
                role: n["role"].as_str().unwrap_or("").into(),
                title: n["title"].as_str().map(str::to_string),
                value: None,
                description: None,
                frame: None,
                enabled: None,
                depth: 1,
            })
            .collect())
    }
    fn press(&self, _pid: i32, _r: &str) -> Result<()> {
        Err(unverified("Pressing controls"))
    }
    fn set_value(&self, _pid: i32, _r: &str, _text: &str) -> Result<()> {
        Err(unverified("Filling in controls"))
    }
    fn click(&self, _x: f64, _y: f64, _right: bool, _count: u32) -> Result<()> {
        Err(unverified("Clicking"))
    }
    fn type_text(&self, pid: i32, text: &str) -> Result<()> {
        self.focus(pid)?;
        let session = self.windows_session().unwrap_or(Session::Unknown);
        if session != Session::Unlocked {
            return Err(crate::desktop::session_problem(session));
        }
        let escaped: String = text
            .chars()
            .map(|c| if "+^%~(){}[]".contains(c) { format!("{{{c}}}") } else { c.to_string() })
            .collect();
        ps(&format!("{UIA} [System.Windows.Forms.SendKeys]::SendWait('{}')", escaped.replace('\'', "''")))
            .map(|_| ())
            .map_err(|_| crate::desktop::uncertain())
    }
    fn key(&self, _pid: i32, _combo: &str) -> Result<()> {
        Err(unverified("Pressing keys"))
    }
    fn scroll(&self, _x: f64, _y: f64, _dx: f64, _dy: f64) -> Result<()> {
        Err(unverified("Scrolling"))
    }
    fn screenshot(&self, _: Capture<'_>) -> Result<Vec<u8>> {
        Err(unverified("Screen pictures"))
    }
    fn owner_at(&self, _x: f64, _y: f64) -> Result<Option<i32>> {
        Err(unverified("Finding the app under a point"))
    }
}
