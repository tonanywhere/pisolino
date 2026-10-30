// Lifecycle contract for the owned per-profile Codex app server: it is started
// once, reused across prepare cycles, and its process and socket directory are
// gone once the driver is dropped.
use pisolino::adapter::{codex::Driver, AgentDriver};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

fn fake_environment(root: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let home = root.join("codex-home");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("deepseek.config.toml"),
        concat!(
            "model_provider = \"deepseek\"\n",
            "model = \"deepseek-flash\"\n",
            "model_context_window = 1048576\n",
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
    (
        root.join("args.log"),
        root.join("spawns.log"),
        root.join("pid"),
        home,
    )
}

#[test]
fn a_profile_launch_owns_one_app_server_and_cleans_it_up() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let (args_log, spawns_log, pid_file, _home) = fake_environment(root);
    std::env::set_var("FAKE_APP_SERVER_ARGS", &args_log);
    std::env::set_var("FAKE_APP_SERVER_SPAWNS", &spawns_log);
    std::env::set_var("FAKE_APP_SERVER_PID", &pid_file);

    let launch: Vec<OsString> = ["-p", "deepseek", "--no-alt-screen", "hello"]
        .into_iter()
        .map(Into::into)
        .collect();
    let mut driver = Driver::new(&launch).unwrap();
    driver.prepare(&launch).unwrap();
    let recorded = fs::read_to_string(&args_log).unwrap();
    let mut lines = recorded.lines();
    let socket = PathBuf::from(lines.next().expect("socket path was not forwarded"));
    let overrides: Vec<&str> = lines.collect();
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

    driver.prepare(&launch).unwrap();
    assert_eq!(
        fs::read_to_string(&spawns_log).unwrap().lines().count(),
        1,
        "a second prepare must reuse the running server"
    );
    let pid: u32 = fs::read_to_string(&pid_file)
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
}
