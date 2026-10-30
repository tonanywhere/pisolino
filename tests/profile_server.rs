// Lifecycle contract for the owned per-profile Codex app server: it is started
// once, reused across prepare cycles, and its process group and socket
// directory are gone once the driver is dropped. A profile that needs Codex's
// own layering keeps the shared daemon instead.
use pisolino::adapter::{codex::Driver, AgentDriver};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Paths {
    args: PathBuf,
    spawns: PathBuf,
    pid: PathBuf,
    home: PathBuf,
}

fn prepare_environment(root: &Path) -> Paths {
    let home = root.join("codex-home");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("deepseek.config.toml"),
        concat!(
            "model_provider = \"deepseek\"\n",
            "model = \"deepseek-flash\"\n",
            "model_context_window = 1048576\n",
        ),
    )
    .unwrap();
    fs::write(
        home.join("layered.config.toml"),
        concat!(
            "model_provider = \"deepseek\"\n",
            "[permissions.workspace_write]\n",
            "extends = \":workspace\"\n",
        ),
    )
    .unwrap();
    let mut path = vec![format!(
        "{}/tests/fake-app-server",
        env!("CARGO_MANIFEST_DIR")
    )];
    path.extend(
        std::env::var("PATH")
            .unwrap_or_default()
            .split(':')
            .map(str::to_owned)
            .filter(|entry| !entry.is_empty() && !entry.contains("fake-app-server")),
    );
    std::env::set_var("PATH", path.join(":"));
    std::env::set_var("CODEX_HOME", &home);
    Paths {
        args: root.join("args.log"),
        spawns: root.join("spawns.log"),
        pid: root.join("pid"),
        home,
    }
}

fn launch(profile: &str) -> Vec<OsString> {
    ["-p", profile, "--no-alt-screen", "hello"]
        .into_iter()
        .map(Into::into)
        .collect()
}

/// Kills the shared fake even when an assertion panics mid-test.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Wait for a killed process or zombie to leave /proc.
fn wait_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Path::new(&format!("/proc/{pid}")).exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "process {pid} outlived the driver"
    );
}

fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(path.exists(), "{} never appeared", path.display());
}

#[test]
fn profile_launches_own_their_server_only_when_the_profile_is_flat() {
    let directory = tempfile::tempdir().unwrap();
    let paths = prepare_environment(directory.path());
    std::env::set_var("FAKE_APP_SERVER_ARGS", &paths.args);
    std::env::set_var("FAKE_APP_SERVER_SPAWNS", &paths.spawns);
    std::env::set_var("FAKE_APP_SERVER_PID", &paths.pid);

    // A flat profile owns one server: forwarded scalars, reused on prepare,
    // and fully gone after the driver is dropped.
    let flat = launch("deepseek");
    let mut driver = Driver::new(&flat).unwrap();
    driver.prepare(&flat).unwrap();
    let recorded = fs::read_to_string(&paths.args).unwrap();
    let mut lines = recorded.lines();
    let socket = PathBuf::from(lines.next().expect("socket path was not forwarded"));
    assert_eq!(
        lines.collect::<Vec<_>>(),
        vec![
            "-c",
            "model_provider=\"deepseek\"",
            "-c",
            "model=\"deepseek-flash\"",
            "-c",
            "model_context_window=1048576",
        ],
        "the profile's top-level scalars must reach the owned server"
    );
    assert!(socket.exists(), "the owned server did not bind its socket");
    driver.prepare(&flat).unwrap();
    assert_eq!(
        fs::read_to_string(&paths.spawns).unwrap().lines().count(),
        1,
        "a second prepare must reuse the running server"
    );

    // Editing the profile while the client sleeps restarts the server with the
    // new values instead of waking into the old provider.
    fs::write(
        paths.home.join("deepseek.config.toml"),
        "model_provider = \"deepseek\"\nmodel = \"deepseek-v2\"\n",
    )
    .unwrap();
    driver.prepare(&flat).unwrap();
    let restarted = fs::read_to_string(&paths.args).unwrap();
    let mut restarted_lines = restarted.lines();
    let new_socket = PathBuf::from(restarted_lines.next().expect("socket path"));
    assert_eq!(
        restarted_lines.collect::<Vec<_>>(),
        vec![
            "-c",
            "model_provider=\"deepseek\"",
            "-c",
            "model=\"deepseek-v2\""
        ],
        "the restarted server must carry the edited profile"
    );
    assert_ne!(new_socket, socket);
    assert_eq!(
        fs::read_to_string(&paths.spawns).unwrap().lines().count(),
        2,
        "an edited profile must start a new server"
    );
    assert!(
        !socket.parent().expect("socket parent").exists(),
        "the replaced server's socket directory stayed"
    );
    let pid: u32 = fs::read_to_string(&paths.pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(driver);
    assert!(
        !new_socket.parent().expect("socket parent").exists(),
        "the private socket directory outlived the driver"
    );
    wait_gone(pid);

    // A profile with a table keeps the shared daemon: no owned server starts.
    fs::remove_file(&paths.args).unwrap();
    fs::remove_file(&paths.spawns).unwrap();
    let shared_dir = paths.home.join("app-server-control");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_socket = shared_dir.join("app-server-control.sock");
    let mut shared = KillOnDrop(
        std::process::Command::new(format!(
            "{}/tests/fake-app-server/codex",
            env!("CARGO_MANIFEST_DIR")
        ))
        .args(["--listen", &format!("unix://{}", shared_socket.display())])
        .env_remove("FAKE_APP_SERVER_ARGS")
        .env_remove("FAKE_APP_SERVER_SPAWNS")
        .env_remove("FAKE_APP_SERVER_PID")
        .env_remove("FAKE_APP_SERVER_IGNORE_TERM")
        .env_remove("FAKE_APP_SERVER_GRANDCHILD")
        .spawn()
        .unwrap(),
    );
    wait_for(&shared_socket);
    let layered = launch("layered");
    let mut driver = Driver::new(&layered).unwrap();
    driver.prepare(&layered).unwrap();
    assert!(
        !paths.spawns.exists(),
        "a layered profile must not start an owned server"
    );
    drop(driver);
    assert!(
        shared.0.try_wait().unwrap().is_none(),
        "dropping the driver killed the shared server"
    );
    assert!(shared_socket.exists(), "the shared socket disappeared");
    drop(shared);

    // A server that ignores SIGTERM and owns a child still goes down: the
    // driver escalates to SIGKILL for the whole group.
    fs::write(
        paths.home.join("stubborn.config.toml"),
        "model_provider = \"deepseek\"\nmodel = \"deepseek-flash\"\n",
    )
    .unwrap();
    let grandchild_pid = paths.home.join("grandchild.pid");
    std::env::set_var("FAKE_APP_SERVER_IGNORE_TERM", "1");
    std::env::set_var("FAKE_APP_SERVER_GRANDCHILD", "1");
    std::env::set_var("FAKE_APP_SERVER_GRANDCHILD_PID", &grandchild_pid);
    let stubborn = launch("stubborn");
    let mut driver = Driver::new(&stubborn).unwrap();
    driver.prepare(&stubborn).unwrap();
    let server_pid: u32 = fs::read_to_string(&paths.pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let child_pid: u32 = fs::read_to_string(&grandchild_pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(Path::new(&format!("/proc/{child_pid}")).exists());
    drop(driver);
    wait_gone(server_pid);
    wait_gone(child_pid);
}
