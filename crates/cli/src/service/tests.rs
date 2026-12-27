use super::*;
use crate::engine::{EngineCmd, ServiceCmd};
use crate::{Cli, Cmd};
use clap::Parser;

const LAUNCHD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.chausar.engine</string>
  <key>ProgramArguments</key>
  <array>
    <string>Chausar &amp; Tools/chausar</string><string>--home</string><string>Chausar &amp; Home</string>
    <string>serve</string><string>--addr</string><string>127.0.0.1:4680</string>
@flags@  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>@log@</string>
  <key>StandardErrorPath</key><string>@log@</string>
</dict>
</plist>
"#;

const SYSTEMD: &str = r#"[Unit]
Description=Chausar engine
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart="Chausar & Tools/chausar" --home "Chausar & Home" serve --addr 127.0.0.1:4680@flags@
Environment=CHAUSAR_KEY=file
Restart=on-failure
RestartSec=5
KillSignal=SIGTERM
TimeoutStopSec=30
NoNewPrivileges=yes
PrivateTmp=yes
UMask=0077

[Install]
WantedBy=@target@
"#;

const WINDOWS_TASK: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Chausar engine</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
    <Hidden>true</Hidden>
  </Settings>
  <Actions><Exec><Command>Chausar &amp; Tools/chausar</Command><Arguments>--home "Chausar &amp; Home" serve --addr 127.0.0.1:4680@flags@</Arguments></Exec></Actions>
</Task>
"#;

#[test]
fn service_definitions_preserve_each_explicit_api_opt_in() {
    let cases: &[(&[&str], &str, &str)] = &[
        (&[], "", ""),
        (&["--openai-compat"], "    <string>--openai-compat</string>\n", " --openai-compat"),
        (&["--mcp-client"], "    <string>--mcp-client</string>\n", " --mcp-client"),
        (
            &["--openai-compat", "--mcp-client"],
            "    <string>--openai-compat</string>\n    <string>--mcp-client</string>\n",
            " --openai-compat --mcp-client",
        ),
    ];
    let exe = Path::new("Chausar & Tools/chausar");
    let home = Path::new("Chausar & Home");
    let log = format!("Chausar &amp; Home{}logs/engine.out", std::path::MAIN_SEPARATOR);
    for &(cli_flags, plist_flags, command_flags) in cases {
        for command in ["print", "install"] {
            let cli = Cli::try_parse_from(
                ["chausar", "--home", "Chausar & Home", "service", command]
                    .into_iter()
                    .chain(cli_flags.iter().copied()),
            )
            .unwrap();
            let Cmd::Engine(EngineCmd::Service {
                cmd: ServiceCmd::Print { args } | ServiceCmd::Install { args, enable: false },
            }) = cli.cmd
            else {
                panic!("expected service {command} with {cli_flags:?}");
            };
            assert_eq!(
                launchd(exe, home, &args),
                LAUNCHD.replace("@flags@", plist_flags).replace("@log@", &log),
                "{command} {cli_flags:?}"
            );
            assert_eq!(
                systemd(exe, home, &args),
                SYSTEMD.replace("@flags@", command_flags).replace("@target@", "default.target"),
                "{command} {cli_flags:?}"
            );
            assert_eq!(
                windows_task(exe, home, &args),
                WINDOWS_TASK.replace("@flags@", command_flags),
                "{command} {cli_flags:?}"
            );
            assert_eq!(
                systemd(exe, home, &Args { system: true, ..args }),
                SYSTEMD.replace("@flags@", command_flags).replace("@target@", "multi-user.target"),
                "{command} {cli_flags:?}"
            );
        }
    }
}

#[test]
fn opted_in_service_requires_a_loopback_address() {
    for (openai_compat, mcp_client) in [(true, false), (false, true), (true, true)] {
        for addr in ["0.0.0.0:4680", "[::]:4680", "192.0.2.1:4680"] {
            let args = Args { addr: addr.parse().unwrap(), openai_compat, mcp_client, system: false };
            let result = plan(Path::new("chausar"), Path::new("Chausar Home"), &args);
            assert!(
                matches!(result, Err(error) if error.to_string().contains("requires a loopback address"))
            );
        }
        for addr in ["127.0.0.1:5000", "[::1]:5000"] {
            let args = Args { addr: addr.parse().unwrap(), openai_compat, mcp_client, system: false };
            assert!(args.check_reach().is_ok());
        }
    }
}
