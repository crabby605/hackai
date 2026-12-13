//! Run with cargo test -p hackai --test command_cases.
use std::{
    fs, io,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> io::Result<Self> {
        let sandbox =
            Self(std::env::temp_dir().join(format!("hackai-cli-{}", uuid::Uuid::new_v4())));
        for name in ["home", "project", "config", "data", "cache"] {
            fs::create_dir_all(sandbox.0.join(name))?;
        }
        Ok(sandbox)
    }

    fn run(&self, args: &[&str]) -> io::Result<Output> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hackai"));
        command.env_clear();
        // Windows needs its system directory even when user settings are isolated.
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system_root);
        }
        command
            .env("HOME", self.0.join("home"))
            .env("USERPROFILE", self.0.join("home"))
            .env("APPDATA", self.0.join("config"))
            .env("LOCALAPPDATA", self.0.join("data"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .current_dir(self.0.join("project"))
            .stdin(Stdio::null())
            .args(args)
            .output()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Case<'a> {
    args: &'a [&'a str],
    code: i32,
    contains: &'a str,
}

impl Case<'_> {
    fn check(&self, sandbox: &Sandbox) -> io::Result<Output> {
        let output = sandbox.run(self.args)?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(self.code),
            "{:?}: {stdout}{stderr}",
            self.args
        );
        assert!(
            stdout.contains(self.contains) || stderr.contains(self.contains),
            "{:?}: expected {:?}; got {stdout}{stderr}",
            self.args,
            self.contains
        );
        Ok(output)
    }
}

#[test]
fn every_advertised_command_has_working_help() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let mut pending = vec![Vec::<String>::new()];
    while let Some(path) = pending.pop() {
        let mut args: Vec<_> = path.iter().map(String::as_str).collect();
        args.push("--help");
        let result = Case {
            args: &args,
            code: 0,
            contains: "Usage:",
        }
        .check(&sandbox)?;
        let help = String::from_utf8_lossy(&result.stdout);
        if let Some((_, commands)) = help.split_once("\nCommands:\n") {
            for line in commands.lines().take_while(|line| line.starts_with("  ")) {
                if let Some(name) = line
                    .split_whitespace()
                    .next()
                    .filter(|name| *name != "help")
                {
                    let mut subcommand = path.clone();
                    subcommand.push(name.to_owned());
                    pending.push(subcommand);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn command_behavior_cases() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    for case in [
        Case {
            args: &["--version"],
            code: 0,
            contains: env!("CARGO_PKG_VERSION"),
        },
        Case {
            args: &["not-a-command"],
            code: 2,
            contains: "unrecognized subcommand",
        },
        Case {
            args: &["api"],
            code: 2,
            contains: "--path",
        },
        Case {
            args: &["export", "--upload"],
            code: 2,
            contains: "--preview",
        },
        Case {
            args: &["queue", "list"],
            code: 0,
            contains: "Queue is empty.",
        },
        Case {
            args: &["queue", "clear"],
            code: 0,
            contains: "Queue cleared.",
        },
        Case {
            args: &["queue", "list"],
            code: 0,
            contains: "Queue is empty.",
        },
    ] {
        case.check(&sandbox)?;
    }
    Ok(())
}
