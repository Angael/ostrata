use crate::{
    library::*,
    sync::{auth, run, validate},
};
use anyhow::{Result, ensure};
use std::process::Command;

pub fn notify(message: &str) {
    #[cfg(target_os = "linux")]
    let _ = run(Command::new("notify-send").args(["Ostrata · Skills synced", message]));
    #[cfg(target_os = "macos")]
    let _ = run(Command::new("osascript").args([
        "-e",
        "on run argv\ndisplay notification (item 1 of argv) with title \"Ostrata\"\nend run",
        message,
    ]));
    #[cfg(windows)]
 let _=run(Command::new("powershell.exe").env("OSTRATA_MESSAGE",message).args(["-NoProfile","-NonInteractive","-Command",r#"Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[Drawing.SystemIcons]::Information; $n.Visible=$true; $n.ShowBalloonTip(5000,'Ostrata',$env:OSTRATA_MESSAGE,'Info'); Start-Sleep 6; $n.Dispose()"#]));
}
pub fn set(lib: &mut Library, minutes: Option<u32>) -> Result<()> {
    let _lock = lib.lock()?;
    if let Some(m) = minutes {
        ensure!((5..=1440).contains(&m), "Use a 5–1440 minute interval");
        validate(&lib.config)?;
        ensure!(!lib.config.selected.is_empty(), "Choose tags to sync first");
        auth()?;
    } else if !lib.config.scheduled {
        return Ok(());
    }
    let exe = std::env::current_exe()?.to_string_lossy().to_string();
    let env: Vec<_> = [
        "PATH",
        "CODEX_HOME",
        "CLAUDE_CONFIG_DIR",
        "GH_CONFIG_DIR",
        "XDG_CONFIG_HOME",
    ]
    .iter()
    .filter_map(|k| std::env::var(k).ok().map(|v| (*k, v)))
    .collect();
    #[cfg(target_os = "linux")]
    {
        let dir = dirs::config_dir().unwrap().join("systemd/user");
        let ctl = |args: &[&str]| run(Command::new("systemctl").arg("--user").args(args));
        let unit = dir.join("ostrata.service");
        let timer = dir.join("ostrata.timer");
        if let Some(m) = minutes {
            let quote = |s: &str| {
                s.replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('%', "%%")
                    .replace('\n', "\\n")
            };
            let vars = env
                .iter()
                .map(|(k, v)| format!("Environment=\"{k}={}\"\n", quote(v)))
                .collect::<String>();
            atomic(&unit,format!("[Unit]\nDescription=Ostrata skill sync\n[Service]\nType=oneshot\n{vars}ExecStart=\"{}\" sync --background\n",quote(&exe)).as_bytes())?;
            atomic(&timer,format!("[Unit]\nDescription=Ostrata sync every {m} minutes\n[Timer]\nOnActiveSec={m}min\nOnUnitActiveSec={m}min\n[Install]\nWantedBy=timers.target\n").as_bytes())?;
            ctl(&["daemon-reload"])?;
            ctl(&["enable", "ostrata.timer"])?;
            ctl(&["restart", "ostrata.timer"])?;
        } else {
            ctl(&["disable", "--now", "ostrata.timer"])?;
            for f in [unit, timer] {
                if f.exists() {
                    std::fs::remove_file(f)?;
                }
            }
            ctl(&["daemon-reload"])?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let file = dirs::home_dir()
            .unwrap()
            .join("Library/LaunchAgents/app.ostrata.sync.plist");
        let domain = format!("gui/{}", run(Command::new("id").arg("-u"))?);
        if file.exists() {
            let _ =
                run(Command::new("launchctl")
                    .args(["bootout", &format!("{domain}/app.ostrata.sync")]));
            std::fs::remove_file(&file)?;
        }
        if let Some(m) = minutes {
            let xml = |s: &str| {
                s.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            };
            let vars = env
                .iter()
                .map(|(k, v)| format!("<key>{k}</key><string>{}</string>", xml(v)))
                .collect::<String>();
            atomic(&file,format!(r#"<plist version="1.0"><dict><key>Label</key><string>app.ostrata.sync</string><key>ProgramArguments</key><array><string>{}</string><string>sync</string><string>--background</string></array><key>EnvironmentVariables</key><dict>{vars}</dict><key>StartInterval</key><integer>{}</integer></dict></plist>"#,xml(&exe),m*60).as_bytes())?;
            run(Command::new("launchctl")
                .args(["bootstrap", &domain])
                .arg(file))?;
        }
    }
    #[cfg(windows)]
    {
        if let Some(m) = minutes {
            run(Command::new("schtasks.exe").args([
                "/Create",
                "/SC",
                "MINUTE",
                "/MO",
                &m.to_string(),
                "/TN",
                "Ostrata Sync",
                "/TR",
                &format!("\"{exe}\" sync --background"),
                "/IT",
                "/F",
            ]))?;
        } else {
            run(Command::new("schtasks.exe").args(["/Delete", "/TN", "Ostrata Sync", "/F"]))?;
        }
    }
    lib.config.scheduled = minutes.is_some();
    if let Some(m) = minutes {
        lib.config.interval = m;
    }
    lib.persist()
}
