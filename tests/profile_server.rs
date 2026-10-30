// Lifecycle contract for the owned per-profile Codex app server: it is started
// once, reused while the profile's forwarded values are unchanged, restarted
// when they change, and its process group and socket directory are gone once
// the driver is dropped. A layered profile keeps the shared daemon instead.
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

fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(path.exists(), "{} never appeared", path.display());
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

fn recorded(paths: &Paths) -> (PathBuf, Vec<String>) {
    let text = fs::read_to_string(&paths.args).unwrap();
    let mut lines = text.lines();
    let socket = PathBuf::from(lines.next().expect("socket path was not forwarded"));
    (socket, lines.map(str::to_owned).collect())
}

fn owned_pid(paths: &Paths) -> u32 {
    fs::read_to_string(&paths.pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn profile_launches_own_their_server_only_when_the_profile_is_flat() {
    let directory = tempfile::tempdir().unwrap();
    let paths = prepare_environment(directory.path());
    std::env::set_var("FAKE_APP_SERVER_ARGS", &paths.args);
    std::env::set_var("FAKE_APP_SERVER_SPAWNS", &paths.spawns);
    std::env::set_var("FAKE_APP_SERVER_PID", &paths.pid);

    // The shared daemon, served by a second fake, must survive every step.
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

    // A flat profile owns one server carrying its scalars, reused unchanged.
    let flat = launch("deepseek");
    let mut driver = Driver::new(&flat).unwrap();
    driver.prepare(&flat).unwrap();
    let (socket, overrides) = recorded(&paths);
    assert_eq!(
        overrides,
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
        "an unchanged profile must reuse the running server"
    );

    // Editing the profile while the client sleeps restarts the server with it.
    let first_pid = owned_pid(&paths);
    fs::write(
        paths.home.join("deepseek.config.toml"),
        "model_provider = \"deepseek\"\nmodel = \"deepseek-v2\"\n",
    )
    .unwrap();
    driver.prepare(&flat).unwrap();
    let (edited_socket, edited) = recorded(&paths);
    assert_eq!(
        edited,
        vec![
            "-c",
            "model_provider=\"deepseek\"",
            "-c",
            "model=\"deepseek-v2\""
        ],
        "the restarted server must carry the edited profile"
    );
    assert_ne!(edited_socket, socket);
    assert_eq!(
        fs::read_to_string(&paths.spawns).unwrap().lines().count(),
        2,
        "an edited profile must start a new server"
    );
    assert!(
        !socket.parent().expect("socket parent").exists(),
        "the replaced server's socket directory stayed"
    );
    wait_gone(first_pid);

    // A profile that now needs Codex's layering releases the owned server and
    // falls back to the shared daemon.
    let second_pid = owned_pid(&paths);
    fs::write(
        paths.home.join("deepseek.config.toml"),
        concat!(
            "model_provider = \"deepseek\"\n",
            "[permissions.workspace_write]\n",
            "extends = \":workspace\"\n",
        ),
    )
    .unwrap();
    driver.prepare(&flat).unwrap();
    wait_gone(second_pid);
    assert!(
        !edited_socket.parent().expect("socket parent").exists(),
        "the owned socket directory stayed after the fallback"
    );
    assert_eq!(
        fs::read_to_string(&paths.spawns).unwrap().lines().count(),
        2,
        "a layered profile must not start an owned server"
    );
    assert!(
        shared.0.try_wait().unwrap().is_none(),
        "the shared server died"
    );
    assert!(shared_socket.exists(), "the shared socket disappeared");
    drop(driver);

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
    let server_pid = owned_pid(&paths);
    let child_pid: u32 = fs::read_to_string(&grandchild_pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(Path::new(&format!("/proc/{child_pid}")).exists());
    drop(driver);
    wait_gone(server_pid);
    wait_gone(child_pid);

    assert!(
        shared.0.try_wait().unwrap().is_none(),
        "a drop killed the shared server"
    );
    assert!(shared_socket.exists(), "the shared socket disappeared");
}
