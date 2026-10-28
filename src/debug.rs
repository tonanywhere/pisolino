use std::io::Write;

pub(crate) enum DebugTarget {
    Off,
    Stderr,
    File(std::fs::File),
}

impl DebugTarget {
    pub(crate) fn from_env() -> Self {
        let Some(value) = std::env::var_os("PISOLINO_DEBUG") else {
            return Self::Off;
        };
        // The client's fullscreen TUI shares stderr, so diagnostics go to a file
        // unless stderr is redirected away from the terminal.
        if !value.is_empty() && value != "0" && value != "1" {
            let path = std::path::PathBuf::from(value.as_os_str());
            return match std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                Ok(file) => Self::File(file),
                Err(error) => {
                    // The client owns a terminal stderr; only warn when redirected.
                    if unsafe { libc::isatty(2) } != 1 {
                        eprintln!(
                            "pisolino: cannot open debug file {}: {error}",
                            path.display()
                        );
                    }
                    Self::Off
                }
            };
        }
        if unsafe { libc::isatty(2) } == 1 {
            Self::Off
        } else {
            Self::Stderr
        }
    }

    pub(crate) fn is_off(&self) -> bool {
        matches!(self, Self::Off)
    }

    pub(crate) fn write(&mut self, message: &str) {
        match self {
            Self::Off => {}
            Self::Stderr => eprintln!("\r\npisolino debug: {message}\r"),
            Self::File(file) => {
                let _ = writeln!(file, "pisolino debug: {message}");
                let _ = file.flush();
            }
        }
    }
}

/// Emit one debug line through the configured target.
pub(crate) fn emit(message: &str) {
    DebugTarget::from_env().write(message);
}
