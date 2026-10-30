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
    let pid: u32 = fs::read_to_string(&paths.pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(driver);
    assert!(
        !socket.parent().expect("socket parent").exists(),
        "the private socket directory outlived the driver"
    );
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "the owned app server outlived the driver"
    );

    // A profile with a table keeps the shared daemon: no owned server starts.
    fs::remove_file(&paths.args).unwrap();
    fs::remove_file(&paths.spawns).unwrap();
    let shared_dir = paths.home.join("app-server-control");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_socket = shared_dir.join("app-server-control.sock");
    let mut shared = std::process::Command::new(format!(
        "{}/tests/fake-app-server/codex",
        env!("CARGO_MANIFEST_DIR")
    ))
    .args(["--listen", &format!("unix://{}", shared_socket.display())])
    .env_remove("FAKE_APP_SERVER_ARGS")
    .env_remove("FAKE_APP_SERVER_SPAWNS")
    .env_remove("FAKE_APP_SERVER_PID")
    .spawn()
    .unwrap();
    wait_for(&shared_socket);
    let layered = launch("layered");
    let mut driver = Driver::new(&layered).unwrap();
    driver.prepare(&layered).unwrap();
    assert!(
        !paths.spawns.exists(),
        "a layered profile must not start an owned server"
    );
    drop(driver);
    shared.kill().unwrap();
    shared.wait().unwrap();
}
